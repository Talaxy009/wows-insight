package com.talaxy.wowsinsight.ui.arena

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import com.talaxy.wowsinsight.R
import com.talaxy.wowsinsight.data.bridge.ArenaPoll
import com.talaxy.wowsinsight.data.bridge.BridgeDiscovery
import com.talaxy.wowsinsight.data.bridge.BridgeException
import com.talaxy.wowsinsight.data.bridge.DiscoveredBridge
import com.talaxy.wowsinsight.data.bridge.PairingInfo
import com.talaxy.wowsinsight.data.bridge.PairingStore
import com.talaxy.wowsinsight.data.model.ArenaModes
import com.talaxy.wowsinsight.data.model.ArenaParticipant
import com.talaxy.wowsinsight.data.model.ArenaRoster
import com.talaxy.wowsinsight.data.model.ArenaRules
import com.talaxy.wowsinsight.data.model.ArenaShipQuery
import com.talaxy.wowsinsight.data.model.ArenaSide
import com.talaxy.wowsinsight.data.model.ArenaSnapshot
import com.talaxy.wowsinsight.data.model.BattleMode
import com.talaxy.wowsinsight.data.model.GameServer
import com.talaxy.wowsinsight.data.model.ModeStats
import com.talaxy.wowsinsight.data.model.ShipInfo
import com.talaxy.wowsinsight.data.model.shipQueries
import com.talaxy.wowsinsight.data.repository.ArenaPlayerStats
import com.talaxy.wowsinsight.data.repository.ArenaRepository
import com.talaxy.wowsinsight.data.repository.ArenaShipStats
import com.talaxy.wowsinsight.ui.util.UiText
import com.talaxy.wowsinsight.util.runCatchingCancellable
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.sync.withPermit
import java.time.Clock
import java.time.Instant

/** Where the page is in the connect / poll cycle. */
enum class ArenaConnection { UNPAIRED, CONNECTING, CONNECTED, DISCONNECTED }

/** What one of the two cells of a row currently shows. */
enum class ArenaCellState { LOADING, LOADED, NO_STATS, HIDDEN, FAILED, BOT }

/**
 * One roster row.
 *
 * The two cells are independent: layer 1 fills the ship cell, layer 2 the
 * player cell, and one of them failing never hides the other.
 *
 * [accountId] is `null` until the nickname has been resolved; the file's own
 * `id` is an entity id and is never used for it.
 */
data class ArenaRow(
    val id: String,
    val accountId: Long?,
    val shipId: Long,
    val side: ArenaSide,
    val isQueryable: Boolean,
    val nickname: String?,
    val clanTag: String? = null,
    val ship: ShipInfo? = null,
    val shipCell: ArenaCellState = ArenaCellState.LOADING,
    val shipStats: ModeStats? = null,
    val playerCell: ArenaCellState = ArenaCellState.LOADING,
    val playerStats: ModeStats? = null,
)

data class ArenaUiState(
    val pairing: PairingInfo? = null,
    val connection: ArenaConnection = ArenaConnection.UNPAIRED,
    val discovered: List<DiscoveredBridge> = emptyList(),
    val isDiscovering: Boolean = false,
    val isPairing: Boolean = false,
    val pairingError: UiText? = null,
    val arenaModifiedAt: Instant? = null,
    val isPreviousBattle: Boolean = false,
    val roster: ArenaRoster? = null,
    val rows: List<ArenaRow> = emptyList(),
    /** The battle type the rows were loaded for; `null` when the file is unknown. */
    val mode: BattleMode? = null,
    val bridgeRealm: GameServer? = null,
    val manualRealm: GameServer? = null,
) {
    /** The realm stats are requested with; `null` asks the user to pick one. */
    val server: GameServer? get() = bridgeRealm ?: manualRealm

    val needsServerChoice: Boolean get() = bridgeRealm == null
}

/** Exponential backoff of the long-poll loop: 1, 2, 4, 8, 16, then 30 seconds. */
internal fun arenaBackoffMillis(attempt: Int): Long {
    val seconds = (1L shl (attempt - 1).coerceIn(0, 5)).coerceAtMost(MAX_BACKOFF_SECONDS)
    return seconds * MILLIS_PER_SECOND
}

private const val MAX_BACKOFF_SECONDS = 30L
private const val MILLIS_PER_SECOND = 1_000L

/**
 * How many rows may be in their first layer at once, and how many requests of
 * the second layer may run at once. A row only holds a first-layer permit for
 * the nickname search and the ship request; it then takes a second-layer
 * permit, so both layers run side by side for different rows.
 */
internal const val SHIP_CONCURRENCY = 10
internal const val PLAYER_CONCURRENCY = 8

/** Builds the display rows of a roster, allies first, in file order. */
internal fun ArenaRoster.toRows(): List<ArenaRow> =
    allies.mapIndexed { index, participant -> participant.toRow(ArenaSide.ALLIES, index) } +
        enemies.mapIndexed { index, participant -> participant.toRow(ArenaSide.ENEMIES, index) }

private fun ArenaParticipant.toRow(side: ArenaSide, index: Int): ArenaRow = ArenaRow(
    id = "${side.name}-$index-$entityId-$shipId",
    accountId = null,
    shipId = shipId,
    side = side,
    isQueryable = isQueryable,
    nickname = nickname,
    shipCell = if (isQueryable) ArenaCellState.LOADING else ArenaCellState.BOT,
    playerCell = if (isQueryable) ArenaCellState.LOADING else ArenaCellState.BOT,
)

/**
 * Owns the arena page: the long-poll loop, the per-row request pipeline and the
 * pairing.
 *
 * Rows are rendered from the game file first and then filled in place, one
 * response at a time, so a slow service never hides the roster. A cancelled
 * request is not an error and never reaches the UI.
 */
class ArenaViewModel(
    private val repository: ArenaRepository,
    private val pairingStore: PairingStore,
    private val discovery: BridgeDiscovery,
    private val clock: Clock = Clock.systemUTC(),
) : ViewModel() {

    private val _uiState = MutableStateFlow(ArenaUiState())
    val uiState = _uiState.asStateFlow()

    private var pollJob: Job? = null
    private var rosterJob: Job? = null
    private var pairJob: Job? = null
    private var discoveryJob: Job? = null
    private var isForeground = false

    init {
        viewModelScope.launch {
            pairingStore.pairing.collect { pairing ->
                _uiState.update { state ->
                    state.copy(
                        pairing = pairing,
                        manualRealm = pairing?.manualServer,
                        connection = if (pairing == null) {
                            ArenaConnection.UNPAIRED
                        } else {
                            state.connection
                        },
                    )
                }
                if (pairing == null) {
                    stopPolling()
                    clearRoster()
                } else if (isForeground) {
                    startPolling()
                }
            }
        }
    }

    /** Called while the page is started; [foregroundSession] wraps it for Compose. */
    fun onForeground() {
        isForeground = true
        if (_uiState.value.pairing != null) startPolling()
    }

    fun onBackground() {
        isForeground = false
        stopPolling()
    }

    /**
     * Suspends for as long as the page is in the foreground. Cancelling it —
     * which `repeatOnLifecycle` does when the app goes to the background —
     * stops the polling without reporting an error.
     */
    suspend fun foregroundSession() {
        onForeground()
        try {
            awaitCancellation()
        } finally {
            onBackground()
        }
    }

    fun reconnect() {
        stopPolling()
        if (_uiState.value.pairing != null) startPolling()
    }

    fun forget() {
        stopPolling()
        viewModelScope.launch { pairingStore.forget() }
    }

    /** Starts discovery for the pairing sheet. */
    fun startDiscovery() {
        if (discoveryJob?.isActive == true) return
        _uiState.update { it.copy(isDiscovering = true, discovered = emptyList()) }
        discoveryJob = viewModelScope.launch {
            discovery.bridges
                .catch { emit(emptyList()) }
                .collect { bridges -> _uiState.update { it.copy(discovered = bridges) } }
        }
    }

    fun stopDiscovery() {
        discoveryJob?.cancel()
        discoveryJob = null
        _uiState.update { it.copy(isDiscovering = false) }
    }

    /** Validates a pairing against the PC and stores it when it answers. */
    fun pair(host: String, port: Int, token: String) {
        if (pairJob?.isActive == true) return
        val pairing = PairingInfo(
            hosts = listOf(host.trim()),
            port = port,
            token = token.trim(),
        )
        _uiState.update { it.copy(isPairing = true, pairingError = null) }
        pairJob = viewModelScope.launch {
            runCatchingCancellable { repository.handshake(pairing) }
                .onSuccess { hello ->
                    pairingStore.save(pairing.copy(name = hello.name))
                    _uiState.update { it.copy(isPairing = false, pairingError = null) }
                }
                .onFailure { failure ->
                    _uiState.update {
                        it.copy(isPairing = false, pairingError = failure.toPairingError())
                    }
                }
        }
    }

    fun dismissPairingError() {
        _uiState.update { it.copy(pairingError = null) }
    }

    /**
     * Stores the realm the user picked. The bridge's own `realm` still wins.
     */
    fun selectServer(server: GameServer) {
        _uiState.update { it.copy(manualRealm = server) }
        viewModelScope.launch { pairingStore.setManualRealm(server) }
        _uiState.value.roster?.let(::loadRoster)
    }

    // --- Polling ---

    private fun startPolling() {
        if (pollJob?.isActive == true) return
        pollJob = viewModelScope.launch {
            _uiState.update { it.copy(connection = ArenaConnection.CONNECTING) }
            var attempt = 0
            var rev: Int? = null
            while (isActive) {
                val pairing = _uiState.value.pairing ?: break
                val outcome = runCatchingCancellable { repository.pollArena(pairing, rev) }
                val poll = outcome.getOrNull()
                if (poll == null) {
                    // Cancellation unwinds through runCatchingCancellable, so
                    // only a real failure gets here.
                    if (outcome.exceptionOrNull() is BridgeException.Unauthorized) {
                        // The bridge no longer accepts the stored key (it was
                        // reset on the PC). Retrying would only spend the
                        // bridge's failure budget for this phone's address, so
                        // the pairing is dropped; the store then reports
                        // "unpaired".
                        pairingStore.forget()
                        break
                    }
                    attempt += 1
                    _uiState.update { it.copy(connection = ArenaConnection.DISCONNECTED) }
                    delay(arenaBackoffMillis(attempt))
                    continue
                }
                attempt = 0
                _uiState.update { it.copy(connection = ArenaConnection.CONNECTED) }
                if (poll is ArenaPoll.Snapshot) {
                    rev = poll.snapshot.rev
                    applySnapshot(poll.snapshot)
                }
            }
        }
    }

    private fun stopPolling() {
        pollJob?.cancel()
        pollJob = null
    }

    private fun applySnapshot(snapshot: ArenaSnapshot) {
        val state = _uiState.value
        val realmChanged = snapshot.realm != state.bridgeRealm
        _uiState.update {
            it.copy(
                arenaModifiedAt = snapshot.arenaModifiedAt,
                bridgeRealm = snapshot.realm,
                isPreviousBattle = ArenaRules.isPreviousBattle(snapshot, clock.instant()),
            )
        }
        val roster = snapshot.roster
        when {
            roster == null -> clearRoster()
            roster.identity != state.roster?.identity || realmChanged -> loadRoster(roster)
            else -> Unit
        }
    }

    private fun clearRoster() {
        rosterJob?.cancel()
        rosterJob = null
        _uiState.update {
            it.copy(roster = null, rows = emptyList(), mode = null, isPreviousBattle = false)
        }
    }

    // --- Roster loading ---

    /**
     * Renders the roster immediately and then fills it in.
     *
     * Cancelling the previous job cancels its unfinished requests, and because
     * the dedupe tables live inside one [loadStats] run a new battle starts from
     * a clean slate.
     */
    private fun loadRoster(roster: ArenaRoster) {
        rosterJob?.cancel()
        _uiState.update {
            it.copy(
                roster = roster,
                rows = roster.toRows(),
                mode = ArenaModes.modeOf(roster.matchGroup),
            )
        }
        rosterJob = viewModelScope.launch {
            // Without a realm the rows stay as rendered and the page asks for one.
            val server = _uiState.value.server ?: return@launch
            loadStats(roster, server)
        }
    }

    /**
     * Fills the roster one row at a time: a row resolves its nickname, asks for
     * its own ship and then for the player's overall numbers. Rows run in
     * parallel, so a row's second layer starts as soon as its own first layer
     * answers instead of waiting for the whole roster.
     */
    private suspend fun loadStats(roster: ArenaRoster, server: GameServer) {
        val mode = ArenaModes.queryMode(roster.matchGroup)
        // Co-op hides the enemy section, so those rows are never requested:
        // they cannot be opened and their numbers would not be shown.
        val hideEnemies = ArenaModes.hidesEnemyTeam(ArenaModes.modeOf(roster.matchGroup))
        val shipPermits = Semaphore(SHIP_CONCURRENCY)
        val playerPermits = Semaphore(PLAYER_CONCURRENCY)
        val accounts = AccountResolver(
            lookup = { nickname -> repository.resolveAccount(nickname, server) },
            onResolved = ::applyAccountOutcome,
        )
        // One request per account and battle, however many rows share it.
        val players = SingleFlight { accountId: Long ->
            playerPermits.withPermit { repository.playerStats(accountId, server, mode) }
        }
        // The encyclopedia only fills ship names no account could provide.
        val names = SingleFlight { shipId: Long ->
            shipPermits.withPermit { repository.shipInfo(shipId, server) }
        }

        coroutineScope {
            roster.shipQueries(includeEnemies = !hideEnemies).map { query ->
                launch {
                    loadQuery(query, server, mode, hideEnemies, shipPermits, accounts, players, names)
                }
            }.joinAll()
        }
    }

    /** One roster query, start to finish. */
    private suspend fun loadQuery(
        query: ArenaShipQuery,
        server: GameServer,
        mode: BattleMode,
        hideEnemies: Boolean,
        shipPermits: Semaphore,
        accounts: AccountResolver,
        players: SingleFlight<Long, ArenaPlayerStats>,
        names: SingleFlight<Long, ShipInfo?>,
    ) {
        // The search belongs to the first layer, so it is covered by the same
        // permit: the number of name searches stays bounded too.
        val accountId = shipPermits.withPermit { accounts.resolve(query.nickname) }.getOrNull()
        if (accountId == null) {
            // The cells already show "no stats" / "failed"; the ship name is
            // still worth asking the encyclopedia for.
            fillShipNameIfNeeded(query.shipId, hideEnemies, names)
            return
        }

        val outcome = runCatchingCancellable {
            shipPermits.withPermit { repository.shipStats(accountId, query.shipId, server, mode) }
        }
        val shipStats = outcome.getOrNull()
        applyShipOutcome(accountId, query.shipId, shipStats)
        if (shipStats?.isHidden == true) {
            // A hidden account has no player cell to wait for either, but its
            // ship name is not part of what it hides.
            fillShipNameIfNeeded(query.shipId, hideEnemies, names)
            return
        }

        // The ship name belongs to the ship cell, so it is filled before the
        // player cell; the request is shared per ship and battle.
        fillShipNameIfNeeded(query.shipId, hideEnemies, names)

        applyPlayerOutcome(accountId, players.run(accountId).getOrNull())
    }

    /** Fills this ship's name from the encyclopedia when no row could. */
    private suspend fun fillShipNameIfNeeded(
        shipId: Long,
        hideEnemies: Boolean,
        names: SingleFlight<Long, ShipInfo?>,
    ) {
        if (!shouldFetchShipName(shipId, hideEnemies)) return
        names.run(shipId).getOrNull()?.let { applyShipName(shipId, it) }
    }

    /**
     * The encyclopedia fills a ship name only when no row of the roster could
     * provide it: every row of this ship has settled without one, so the last
     * row to settle asks for it.
     */
    private fun shouldFetchShipName(shipId: Long, hideEnemies: Boolean): Boolean {
        val rows = _uiState.value.rows.filter {
            it.isQueryable && it.shipId == shipId && (!hideEnemies || it.side == ArenaSide.ALLIES)
        }
        return rows.isNotEmpty() &&
            rows.none { it.ship != null } &&
            rows.none { it.shipCell == ArenaCellState.LOADING }
    }

    private fun applyShipName(shipId: Long, ship: ShipInfo) {
        _uiState.update { state ->
            state.copy(
                rows = state.rows.map { row ->
                    if (row.shipId == shipId && row.ship == null) row.copy(ship = ship) else row
                },
            )
        }
    }

    /**
     * Fills the account of every row with this file nickname. A name that
     * resolves to nothing ends both cells like an account without stats, and a
     * failed lookup like a failed request.
     */
    private fun applyAccountOutcome(nickname: String, result: Result<Long?>) {
        val accountId = result.getOrNull()
        val cell = if (result.isSuccess) ArenaCellState.NO_STATS else ArenaCellState.FAILED
        _uiState.update { state ->
            state.copy(
                rows = state.rows.map { row ->
                    if (!row.isQueryable || !row.nickname.equals(nickname, ignoreCase = true)) return@map row
                    if (accountId != null) {
                        row.copy(accountId = accountId)
                    } else {
                        row.copy(shipCell = cell, playerCell = cell)
                    }
                },
            )
        }
    }

    private fun applyShipOutcome(accountId: Long, shipId: Long, stats: ArenaShipStats?) {
        _uiState.update { state ->
            state.copy(
                rows = state.rows.map { row ->
                    if (row.accountId != accountId || row.shipId != shipId) return@map row
                    if (stats == null) {
                        row.copy(shipCell = ArenaCellState.FAILED)
                    } else {
                        row.copy(
                            nickname = stats.nickname ?: row.nickname,
                            clanTag = stats.clanTag ?: row.clanTag,
                            ship = stats.ship ?: row.ship,
                            shipStats = stats.stats,
                            shipCell = when {
                                // The second layer may already have found a
                                // hidden profile for this account, and that
                                // hides both cells.
                                row.playerCell == ArenaCellState.HIDDEN -> ArenaCellState.HIDDEN
                                stats.isHidden -> ArenaCellState.HIDDEN
                                stats.stats != null -> ArenaCellState.LOADED
                                else -> ArenaCellState.NO_STATS
                            },
                            // A hidden account has no player cell to wait for either.
                            playerCell = if (stats.isHidden) ArenaCellState.HIDDEN else row.playerCell,
                        )
                    }
                },
            )
        }
    }

    private fun applyPlayerOutcome(accountId: Long, stats: ArenaPlayerStats?) {
        _uiState.update { state ->
            state.copy(
                rows = state.rows.map { row ->
                    if (row.accountId != accountId) return@map row
                    if (stats == null) {
                        row.copy(playerCell = ArenaCellState.FAILED)
                    } else {
                        row.copy(
                            playerStats = stats.stats,
                            playerCell = when {
                                stats.isHidden -> ArenaCellState.HIDDEN
                                stats.stats != null -> ArenaCellState.LOADED
                                else -> ArenaCellState.NO_STATS
                            },
                            // A profile without public records hides both cells.
                            shipCell = if (stats.isHidden) ArenaCellState.HIDDEN else row.shipCell,
                        )
                    }
                },
            )
        }
    }

    companion object {
        fun factory(
            repository: ArenaRepository,
            pairingStore: PairingStore,
            discovery: BridgeDiscovery,
        ) = viewModelFactory {
            initializer { ArenaViewModel(repository, pairingStore, discovery) }
        }
    }
}

/**
 * Resolves each nickname at most once per battle, successes, misses and
 * failures included. Concurrent callers of the same name wait for the first
 * one's answer instead of searching again.
 */
private class AccountResolver(
    private val lookup: suspend (String) -> Long?,
    private val onResolved: (String, Result<Long?>) -> Unit,
) {
    private val mutex = Mutex()
    private val answers = mutableMapOf<String, CompletableDeferred<Result<Long?>>>()

    suspend fun resolve(nickname: String): Result<Long?> {
        var owned = false
        // Nicknames are compared ignoring case, like the account search does.
        val answer = mutex.withLock {
            answers.getOrPut(nickname.lowercase()) {
                owned = true
                CompletableDeferred()
            }
        }
        if (!owned) return answer.await()
        try {
            val result = runCatchingCancellable { lookup(nickname) }
            onResolved(nickname, result)
            answer.complete(result)
            return result
        } finally {
            // A cancelled lookup must not leave the waiters hanging.
            if (!answer.isCompleted) answer.cancel()
        }
    }
}

/**
 * Runs one lookup per key and battle and shares its answer with every caller:
 * a request that is still in flight is awaited instead of repeated, and a
 * finished one (success or failure) is returned as is.
 *
 * Cancelling the owner cancels the shared answer, so no waiter can be left
 * hanging once the battle is gone.
 */
private class SingleFlight<K : Any, V>(private val load: suspend (K) -> V) {
    private val mutex = Mutex()
    private val answers = mutableMapOf<K, CompletableDeferred<Result<V>>>()

    suspend fun run(key: K): Result<V> {
        var owned = false
        val answer = mutex.withLock {
            answers.getOrPut(key) {
                owned = true
                CompletableDeferred()
            }
        }
        if (!owned) return answer.await()
        try {
            val result = runCatchingCancellable { load(key) }
            answer.complete(result)
            return result
        } finally {
            // A cancelled lookup must not leave the waiters hanging.
            if (!answer.isCompleted) answer.cancel()
        }
    }
}

/** Copy for the pairing sheet; the connection state never opens a dialog. */
private fun Throwable.toPairingError(): UiText = when (this) {
    is BridgeException.Unauthorized -> UiText.Res(R.string.arena_pair_error_unauthorized)
    is BridgeException.RateLimited -> UiText.Res(R.string.arena_pair_error_rate_limited)
    is BridgeException.Incompatible -> UiText.Res(R.string.arena_pair_error_protocol)
    else -> UiText.Res(R.string.arena_pair_error_unreachable)
}
