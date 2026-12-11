package com.talaxy.wowsinsight

import com.talaxy.wowsinsight.R
import com.talaxy.wowsinsight.data.bridge.ArenaInfoDto
import com.talaxy.wowsinsight.data.bridge.ArenaPoll
import com.talaxy.wowsinsight.data.bridge.ArenaVehicleDto
import com.talaxy.wowsinsight.data.bridge.BridgeDiscovery
import com.talaxy.wowsinsight.data.bridge.BridgeException
import com.talaxy.wowsinsight.data.bridge.BridgeHello
import com.talaxy.wowsinsight.data.bridge.BridgeProtocol
import com.talaxy.wowsinsight.data.bridge.DiscoveredBridge
import com.talaxy.wowsinsight.data.bridge.PairingInfo
import com.talaxy.wowsinsight.data.bridge.PairingStore
import com.talaxy.wowsinsight.data.bridge.toArenaRoster
import com.talaxy.wowsinsight.data.model.ArenaModes
import com.talaxy.wowsinsight.data.model.ArenaSnapshot
import com.talaxy.wowsinsight.data.model.BattleMode
import com.talaxy.wowsinsight.data.model.GameServer
import com.talaxy.wowsinsight.data.model.ModeStats
import com.talaxy.wowsinsight.data.model.PlayerRating
import com.talaxy.wowsinsight.data.model.ShipInfo
import com.talaxy.wowsinsight.data.model.ShipNation
import com.talaxy.wowsinsight.data.repository.ArenaPlayerStats
import com.talaxy.wowsinsight.data.repository.ArenaRepository
import com.talaxy.wowsinsight.data.repository.ArenaShipStats
import com.talaxy.wowsinsight.ui.arena.ArenaCellState
import com.talaxy.wowsinsight.ui.arena.ArenaConnection
import com.talaxy.wowsinsight.ui.arena.ArenaViewModel
import com.talaxy.wowsinsight.ui.arena.arenaBackoffMillis
import com.talaxy.wowsinsight.ui.util.UiText
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.time.Clock
import java.time.Instant
import java.time.ZoneOffset

@OptIn(ExperimentalCoroutinesApi::class)
class ArenaViewModelTest {
    private val dispatcher = StandardTestDispatcher()
    private val clock = Clock.fixed(Instant.parse("2026-12-07T00:30:00Z"), ZoneOffset.UTC)

    private val pairing = PairingInfo(
        name = "DESKTOP",
        hosts = listOf("192.168.1.5"),
        port = 47605,
        token = "0482",
    )

    private val roster = ArenaInfoDto(
        dateTime = "2026-12-07 00:10:00",
        matchGroup = "pvp",
        playerName = "Me",
        vehicles = listOf(
            ArenaVehicleDto(id = 537_000_001, name = "Me", shipId = 2_000, relation = 0),
            ArenaVehicleDto(id = 537_000_002, name = "Ally", shipId = 2_000, relation = 1),
            ArenaVehicleDto(id = 537_000_003, name = "Foe", shipId = 3_000, relation = 2),
            ArenaVehicleDto(id = 0, name = "Bot", shipId = 900, relation = 2),
        ),
    ).toArenaRoster()

    // Real account ids never equal the entity ids of the game file.
    private val accountIds = mapOf("Me" to 2_000_000_001L, "Ally" to 2_000_000_002L, "Foe" to 2_000_000_003L)
    private val entityIds = setOf(537_000_001L, 537_000_002L, 537_000_003L, 0L)

    private val snapshot = ArenaSnapshot(
        rev = 4,
        gameRunning = true,
        realm = GameServer.ASIA,
        arenaModifiedAt = Instant.parse("2026-12-07T00:29:00Z"),
        roster = roster,
    )

    @Before
    fun setUp() {
        Dispatchers.setMain(dispatcher)
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    @Test
    fun backoffDoublesUpToThirtySeconds() {
        assertEquals(1_000L, arenaBackoffMillis(1))
        assertEquals(2_000L, arenaBackoffMillis(2))
        assertEquals(4_000L, arenaBackoffMillis(3))
        assertEquals(8_000L, arenaBackoffMillis(4))
        assertEquals(16_000L, arenaBackoffMillis(5))
        assertEquals(30_000L, arenaBackoffMillis(6))
        assertEquals(30_000L, arenaBackoffMillis(40))
    }

    @Test
    fun anUnpairedPhoneStaysUnpaired() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        val viewModel = ArenaViewModel(repository, FakePairingStore(null), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        advanceUntilIdle()

        assertEquals(ArenaConnection.UNPAIRED, viewModel.uiState.value.connection)
        assertTrue(repository.pollRequests.isEmpty())
    }

    @Test
    fun aFailedPollBacksOffAndASuccessResetsIt() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        var calls = 0
        // The fourth attempt succeeds, which must reset the backoff.
        repository.pollHandler = {
            calls += 1
            if (calls == 4) ArenaPoll.Unchanged else throw BridgeException.Network
        }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        runCurrent()
        assertEquals(1, repository.pollRequests.size)
        assertEquals(ArenaConnection.DISCONNECTED, viewModel.uiState.value.connection)

        advanceTimeBy(999)
        runCurrent()
        assertEquals(1, repository.pollRequests.size)

        // 1 s
        advanceTimeBy(1)
        runCurrent()
        assertEquals(2, repository.pollRequests.size)

        // 2 s
        advanceTimeBy(1_999)
        runCurrent()
        assertEquals(2, repository.pollRequests.size)
        advanceTimeBy(1)
        runCurrent()
        assertEquals(3, repository.pollRequests.size)

        // 4 s: the fourth attempt succeeds and the fifth fails at once.
        advanceTimeBy(3_999)
        runCurrent()
        assertEquals(3, repository.pollRequests.size)
        advanceTimeBy(1)
        runCurrent()
        assertEquals(5, repository.pollRequests.size)

        // The success reset the backoff, so the next retry is one second away
        // instead of the eight seconds the fourth failure would have asked for.
        advanceTimeBy(999)
        runCurrent()
        assertEquals(5, repository.pollRequests.size)
        advanceTimeBy(1)
        runCurrent()
        assertEquals(6, repository.pollRequests.size)

        // Stop the loop so the test scheduler has nothing left to advance.
        viewModel.onBackground()
        runCurrent()
    }

    @Test
    fun stoppingThePollIsNotAnError() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        repository.pollHandler = { awaitCancellation() }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        runCurrent()
        assertEquals(ArenaConnection.CONNECTING, viewModel.uiState.value.connection)

        viewModel.onBackground()
        advanceUntilIdle()

        // A cancelled request must not turn into "disconnected".
        assertEquals(ArenaConnection.CONNECTING, viewModel.uiState.value.connection)
    }

    @Test
    fun theRosterIsRenderedFirstAndThenFilledInPlace() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        val gate = CompletableDeferred<Unit>()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot) else awaitCancellation()
        }
        repository.shipHandler = { request ->
            gate.await()
            if (request.shipId == 2_000L) defaultShipStats() else defaultShipStats().copy(ship = null)
        }
        repository.playerHandler = {
            gate.await()
            defaultPlayerStats()
        }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        runCurrent()

        val before = viewModel.uiState.value
        assertEquals(ArenaConnection.CONNECTED, before.connection)
        assertEquals(BattleMode.PVP, before.mode)
        assertFalse(before.isPreviousBattle)
        assertEquals(4, before.rows.size)
        assertEquals(listOf("Me", "Ally", "Foe", "Bot"), before.rows.map { it.nickname })
        assertEquals(ArenaCellState.LOADING, before.rows[0].shipCell)
        assertEquals(ArenaCellState.LOADING, before.rows[0].playerCell)
        // Bots are listed but never queried.
        assertEquals(ArenaCellState.BOT, before.rows[3].shipCell)
        assertEquals(ArenaCellState.BOT, before.rows[3].playerCell)
        assertNull(before.rows[0].ship)

        gate.complete(Unit)
        advanceUntilIdle()

        val after = viewModel.uiState.value
        assertEquals(ArenaCellState.LOADED, after.rows[0].shipCell)
        assertEquals(ArenaCellState.LOADED, after.rows[0].playerCell)
        assertEquals("Yamato", after.rows[0].nickname)
        assertEquals("[O7]", after.rows[0].clanTag)
        assertEquals("Yamato", after.rows[0].ship?.name)
        assertEquals(1_500, requireNotNull(after.rows[0].shipStats).rating.value)
        assertEquals(1_200, requireNotNull(after.rows[0].playerStats).rating.value)

        // Layer 1: one lookup per nickname, one request per (account, ship).
        // Layer 2: one per account. The encyclopedia only covers ships layer 1
        // could not name.
        assertEquals(listOf("Me", "Ally", "Foe").sorted(), repository.accountRequests.sorted())
        assertEquals(3, repository.shipRequests.size)
        assertEquals(3, repository.playerRequests.size)
        assertEquals(listOf(3_000L), repository.nameRequests)
        assertEquals(
            listOf(2_000_000_001L, 2_000_000_002L, 2_000_000_003L),
            after.rows.take(3).map { it.accountId },
        )
        assertNull(after.rows[3].accountId)
    }

    @Test
    fun cooperativeBattlesDoNotQueryTheHiddenEnemyTeam() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        // A human-looking enemy row, so the test fails if the hidden side is
        // still queried (real co-op enemies are bots and would be filtered
        // anyway).
        val coopRoster = ArenaInfoDto(
            dateTime = "2026-12-07 00:10:00",
            matchGroup = "cooperative",
            playerName = "Me",
            vehicles = listOf(
                ArenaVehicleDto(id = 537_000_001, name = "Me", shipId = 2_000, relation = 0),
                ArenaVehicleDto(id = 537_000_003, name = "Foe", shipId = 3_000, relation = 2),
            ),
        ).toArenaRoster()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot.copy(roster = coopRoster)) else awaitCancellation()
        }
        repository.shipHandler = { defaultShipStats() }
        repository.playerHandler = { defaultPlayerStats() }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        advanceUntilIdle()

        val state = viewModel.uiState.value
        assertEquals(BattleMode.COOP, state.mode)
        assertTrue(ArenaModes.hidesEnemyTeam(state.mode))
        // The enemy row is still in the roster, but it is not enriched.
        assertEquals(2, state.rows.size)
        assertEquals(listOf("Me"), repository.accountRequests)
        assertEquals(1, repository.shipRequests.size)
        assertEquals(1, repository.playerRequests.size)
        assertEquals(ArenaCellState.LOADING, state.rows[1].shipCell)
    }

    @Test
    fun aFailedRowDoesNotHideTheOtherCell() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot) else awaitCancellation()
        }
        repository.shipHandler = { query ->
            if (query.accountId == 2_000_000_002L) throw BridgeException.Network else defaultShipStats()
        }
        repository.playerHandler = { accountId ->
            if (accountId == 2_000_000_001L) throw BridgeException.Network else defaultPlayerStats()
        }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        advanceUntilIdle()

        val rows = viewModel.uiState.value.rows
        assertEquals(ArenaCellState.LOADED, rows[0].shipCell)
        assertEquals(ArenaCellState.FAILED, rows[0].playerCell)
        assertEquals(ArenaCellState.FAILED, rows[1].shipCell)
        assertEquals(ArenaCellState.LOADED, rows[1].playerCell)
    }

    @Test
    fun aRowsSecondLayerStartsBeforeTheRestOfTheRosterIsDone() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        val gate = CompletableDeferred<Unit>()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot) else awaitCancellation()
        }
        // Only the first row answers at once; the other two stay in their first
        // layer until the test opens the gate.
        repository.shipHandler = { query ->
            if (query.accountId != 2_000_000_001L) gate.await()
            defaultShipStats()
        }
        repository.playerHandler = { defaultPlayerStats() }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        runCurrent()

        // The first row's player cell is already requested even though the
        // other rows have not finished their own ship request.
        assertEquals(listOf(2_000_000_001L), repository.playerRequests)
        assertEquals(3, repository.shipRequests.size)

        gate.complete(Unit)
        advanceUntilIdle()

        assertEquals(
            listOf(2_000_000_001L, 2_000_000_002L, 2_000_000_003L),
            repository.playerRequests.sorted(),
        )
        assertTrue(viewModel.uiState.value.rows.take(3).all { it.playerCell == ArenaCellState.LOADED })
    }

    @Test
    fun aHiddenProfileHidesBothCells() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot) else awaitCancellation()
        }
        repository.shipHandler = { defaultShipStats().copy(stats = null) }
        repository.playerHandler = { ArenaPlayerStats(stats = null, isHidden = true) }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        advanceUntilIdle()

        val row = viewModel.uiState.value.rows[0]
        assertEquals(ArenaCellState.HIDDEN, row.shipCell)
        assertEquals(ArenaCellState.HIDDEN, row.playerCell)
    }

    @Test
    fun aHiddenShipAnswerHidesBothCellsAndSkipsTheSecondLayer() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot) else awaitCancellation()
        }
        repository.shipHandler = { defaultShipStats().copy(stats = null, isHidden = true) }
        repository.playerHandler = { error("a hidden account must not reach the second layer") }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        advanceUntilIdle()

        val row = viewModel.uiState.value.rows[0]
        assertEquals(ArenaCellState.HIDDEN, row.shipCell)
        assertEquals(ArenaCellState.HIDDEN, row.playerCell)
        assertEquals(emptyList<Long>(), repository.playerRequests.filter { it == row.accountId })
    }

    @Test
    fun aNewBattleCancelsTheOldRequestsAndStartsOver() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        val secondRoster = ArenaInfoDto(
            dateTime = "2026-12-07 01:10:00",
            matchGroup = "ranked",
            vehicles = listOf(ArenaVehicleDto(id = 9, name = "New", shipId = 4_000, relation = 0)),
        ).toArenaRoster()
        val secondSnapshot = snapshot.copy(rev = 5, roster = secondRoster)

        var polls = 0
        val secondPoll = CompletableDeferred<Unit>()
        repository.pollHandler = {
            when (polls++) {
                0 -> ArenaPoll.Snapshot(snapshot)
                1 -> {
                    secondPoll.await()
                    ArenaPoll.Snapshot(secondSnapshot)
                }

                else -> awaitCancellation()
            }
        }
        repository.shipHandler = { awaitCancellation() }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        runCurrent()
        assertEquals(4, viewModel.uiState.value.rows.size)

        secondPoll.complete(Unit)
        advanceUntilIdle()

        val state = viewModel.uiState.value
        assertEquals(1, state.rows.size)
        assertEquals("New", state.rows.single().nickname)
        assertEquals(BattleMode.RANKED, state.mode)
        // Only the new battle's target is still being requested.
        assertEquals(listOf("Me", "Ally", "Foe", "New"), repository.accountRequests)
    }

    @Test
    fun withoutAnyRealmNothingIsRequestedUntilTheUserPicksOne() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot.copy(realm = null)) else awaitCancellation()
        }
        repository.shipHandler = { defaultShipStats() }
        repository.playerHandler = { defaultPlayerStats() }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        advanceUntilIdle()

        assertNull(viewModel.uiState.value.server)
        assertTrue(viewModel.uiState.value.needsServerChoice)
        assertEquals(4, viewModel.uiState.value.rows.size)
        assertEquals(ArenaCellState.LOADING, viewModel.uiState.value.rows[0].shipCell)
        assertTrue(repository.accountRequests.isEmpty())

        viewModel.selectServer(GameServer.NA)
        advanceUntilIdle()

        assertEquals(GameServer.NA, viewModel.uiState.value.server)
        assertEquals(listOf(GameServer.NA), repository.accountServers.distinct())
        assertEquals(ArenaCellState.LOADED, viewModel.uiState.value.rows[0].shipCell)
    }

    @Test
    fun theBridgeRealmWinsOverTheManualOne() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot) else awaitCancellation()
        }
        repository.shipHandler = { defaultShipStats() }
        repository.playerHandler = { defaultPlayerStats() }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()
        viewModel.onForeground()
        advanceUntilIdle()

        viewModel.selectServer(GameServer.NA)
        advanceUntilIdle()

        assertEquals(GameServer.ASIA, viewModel.uiState.value.server)
        assertEquals(listOf(GameServer.ASIA), repository.accountServers.distinct())
    }

    @Test
    fun bogusEntityIdsAreNeverSentAsAccountIds() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot) else awaitCancellation()
        }
        repository.shipHandler = { defaultShipStats() }
        repository.playerHandler = { defaultPlayerStats() }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        advanceUntilIdle()

        val sent = repository.shipRequests.map { it.accountId } + repository.playerRequests
        assertTrue(sent.isNotEmpty())
        assertTrue(sent.none { it in entityIds })
        assertTrue(sent.all { it in accountIds.values })
    }

    @Test
    fun aRowHasNoAccountToOpenUntilItsNicknameIsResolved() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        val gate = CompletableDeferred<Unit>()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot) else awaitCancellation()
        }
        repository.accountHandler = { name ->
            gate.await()
            accountIds[name]
        }
        repository.shipHandler = { defaultShipStats() }
        repository.playerHandler = { defaultPlayerStats() }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        runCurrent()
        assertTrue(viewModel.uiState.value.rows.all { it.accountId == null })

        gate.complete(Unit)
        advanceUntilIdle()
        assertEquals(2_000_000_001L, viewModel.uiState.value.rows[0].accountId)
        // A bot never gets one.
        assertNull(viewModel.uiState.value.rows[3].accountId)
    }

    @Test
    fun aNicknameThatResolvesToNothingEndsLikeAnAccountWithoutStats() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot) else awaitCancellation()
        }
        repository.accountHandler = { name -> if (name == "Ally") null else accountIds[name] }
        repository.shipHandler = { defaultShipStats() }
        repository.playerHandler = { defaultPlayerStats() }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        advanceUntilIdle()

        val ally = viewModel.uiState.value.rows[1]
        assertNull(ally.accountId)
        assertEquals(ArenaCellState.NO_STATS, ally.shipCell)
        assertEquals(ArenaCellState.NO_STATS, ally.playerCell)
        assertEquals("Ally", ally.nickname)
        assertEquals(ArenaCellState.LOADED, viewModel.uiState.value.rows[0].playerCell)
        // Nothing was requested for the account that does not exist.
        assertEquals(2, repository.shipRequests.size)
        assertEquals(2, repository.playerRequests.size)
    }

    @Test
    fun aFailedLookupFailsBothCellsAndIsNotRetried() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot) else awaitCancellation()
        }
        repository.accountHandler = { name ->
            if (name == "Foe") throw BridgeException.Network else accountIds[name]
        }
        repository.shipHandler = { defaultShipStats() }
        repository.playerHandler = { defaultPlayerStats() }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        advanceUntilIdle()

        val foe = viewModel.uiState.value.rows[2]
        assertEquals(ArenaCellState.FAILED, foe.shipCell)
        assertEquals(ArenaCellState.FAILED, foe.playerCell)
        assertEquals(1, repository.accountRequests.count { it == "Foe" })
    }

    @Test
    fun theSameNicknameIsSearchedOnlyOncePerBattle() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        val twoShips = ArenaInfoDto(
            dateTime = "2026-12-07 00:10:00",
            matchGroup = "pvp",
            vehicles = listOf(
                ArenaVehicleDto(id = 11, name = "Twin", shipId = 2_000, relation = 1),
                ArenaVehicleDto(id = 12, name = "Twin", shipId = 3_000, relation = 2),
                ArenaVehicleDto(id = 13, name = "Twin", shipId = 4_000, relation = 2),
            ),
        ).toArenaRoster()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot.copy(roster = twoShips)) else awaitCancellation()
        }
        // The lookup is still in flight while the other jobs ask for the same name.
        val gate = CompletableDeferred<Unit>()
        repository.accountHandler = {
            gate.await()
            7_000_000_001L
        }
        repository.shipHandler = { defaultShipStats() }
        repository.playerHandler = { defaultPlayerStats() }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        runCurrent()
        assertEquals(listOf("Twin"), repository.accountRequests)
        gate.complete(Unit)
        advanceUntilIdle()

        assertEquals(listOf("Twin"), repository.accountRequests)
        assertEquals(3, repository.shipRequests.size)
        assertTrue(repository.shipRequests.all { it.accountId == 7_000_000_001L })
        assertEquals(listOf(7_000_000_001L), repository.playerRequests)
        assertTrue(viewModel.uiState.value.rows.all { it.accountId == 7_000_000_001L })
    }

    @Test
    fun aNewBattleSearchesTheSameNicknameAgain() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        fun battle(at: String) = ArenaInfoDto(
            dateTime = at,
            matchGroup = "pvp",
            vehicles = listOf(ArenaVehicleDto(id = 21, name = "Me", shipId = 2_000, relation = 0)),
        ).toArenaRoster()
        var polls = 0
        val secondPoll = CompletableDeferred<Unit>()
        repository.pollHandler = {
            when (polls++) {
                0 -> ArenaPoll.Snapshot(snapshot.copy(roster = battle("2026-12-07 00:10:00")))
                1 -> {
                    secondPoll.await()
                    ArenaPoll.Snapshot(snapshot.copy(rev = 5, roster = battle("2026-12-07 00:40:00")))
                }

                else -> awaitCancellation()
            }
        }
        repository.shipHandler = { defaultShipStats() }
        repository.playerHandler = { defaultPlayerStats() }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        advanceUntilIdle()
        assertEquals(listOf("Me"), repository.accountRequests)

        secondPoll.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("Me", "Me"), repository.accountRequests)
    }

    @Test
    fun cancellingTheLookupIsNotAFailure() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        repository.pollHandler = { rev ->
            if (rev == null) ArenaPoll.Snapshot(snapshot) else awaitCancellation()
        }
        repository.accountHandler = { awaitCancellation() }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()
        viewModel.onForeground()
        runCurrent()

        viewModel.onBackground()
        advanceUntilIdle()

        val row = viewModel.uiState.value.rows[0]
        assertEquals(ArenaCellState.LOADING, row.shipCell)
        assertEquals(ArenaCellState.LOADING, row.playerCell)
    }

    @Test
    fun aSnapshotWithoutABattleClearsTheRoster() = runTest(dispatcher) {
        val repository = FakeArenaRepository()
        var polls = 0
        repository.pollHandler = {
            when (polls++) {
                0 -> ArenaPoll.Snapshot(snapshot)
                1 -> ArenaPoll.Snapshot(snapshot.copy(rev = 5, roster = null))
                else -> awaitCancellation()
            }
        }
        val viewModel = ArenaViewModel(repository, FakePairingStore(pairing), FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        advanceUntilIdle()

        assertNull(viewModel.uiState.value.roster)
        assertTrue(viewModel.uiState.value.rows.isEmpty())
    }

    @Test
    fun forgettingThePcStopsEverything() = runTest(dispatcher) {
        val store = FakePairingStore(pairing)
        val repository = FakeArenaRepository()
        repository.pollHandler = { awaitCancellation() }
        val viewModel = ArenaViewModel(repository, store, FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        runCurrent()
        viewModel.forget()
        advanceUntilIdle()

        assertNull(viewModel.uiState.value.pairing)
        assertEquals(ArenaConnection.UNPAIRED, viewModel.uiState.value.connection)
    }

    @Test
    fun pairingValidatesThePcAndStoresIt() = runTest(dispatcher) {
        val store = FakePairingStore(null)
        val repository = FakeArenaRepository()
        val viewModel = ArenaViewModel(repository, store, FakeDiscovery(), clock)
        runCurrent()

        viewModel.pair("192.168.1.5", 47605, "0482")
        advanceUntilIdle()

        assertEquals(1, repository.handshakes)
        assertEquals(pairing, store.state.value)
        assertNull(viewModel.uiState.value.pairingError)
        assertFalse(viewModel.uiState.value.isPairing)
    }

    @Test
    fun aRejectedKeyBecomesAnInlineError() = runTest(dispatcher) {
        val store = FakePairingStore(null)
        val repository = FakeArenaRepository()
        repository.handshakeHandler = { throw BridgeException.Unauthorized }
        val viewModel = ArenaViewModel(repository, store, FakeDiscovery(), clock)
        runCurrent()

        viewModel.pair("192.168.1.5", 47605, "9999")
        advanceUntilIdle()

        assertNull(store.state.value)
        assertEquals(
            UiText.Res(R.string.arena_pair_error_unauthorized),
            viewModel.uiState.value.pairingError,
        )
    }

    @Test
    fun aRateLimitedPairingBecomesAnInlineError() = runTest(dispatcher) {
        val store = FakePairingStore(null)
        val repository = FakeArenaRepository()
        repository.handshakeHandler = { throw BridgeException.RateLimited }
        val viewModel = ArenaViewModel(repository, store, FakeDiscovery(), clock)
        runCurrent()

        viewModel.pair("192.168.1.5", 47605, "9999")
        advanceUntilIdle()

        assertNull(store.state.value)
        assertEquals(
            UiText.Res(R.string.arena_pair_error_rate_limited),
            viewModel.uiState.value.pairingError,
        )
    }

    @Test
    fun aRejectedKeyDuringPollingForgetsThePairing() = runTest(dispatcher) {
        val store = FakePairingStore(pairing)
        val repository = FakeArenaRepository()
        repository.pollHandler = { throw BridgeException.Unauthorized }
        val viewModel = ArenaViewModel(repository, store, FakeDiscovery(), clock)
        runCurrent()

        viewModel.onForeground()
        advanceUntilIdle()

        // The key was reset on the PC: retrying would only spend the bridge's
        // failure budget, so the phone goes back to "not paired" at once.
        assertEquals(1, repository.pollRequests.size)
        assertNull(store.state.value)
        assertEquals(ArenaConnection.UNPAIRED, viewModel.uiState.value.connection)
    }

    private fun defaultShipStats() = ArenaShipStats(
        nickname = "Yamato",
        clanTag = "[O7]",
        ship = ShipInfo(
            shipId = 2_000,
            name = "Yamato",
            tier = 10,
            type = "Battleship",
            nation = ShipNation.JAPAN,
            imageUrl = null,
        ),
        stats = ModeStats(
            stats = TestData.stats(battles = 30, wins = 16, losses = 14),
            rating = PlayerRating(1_500),
            lastBattleTime = null,
        ),
    )

    private fun defaultPlayerStats() = ArenaPlayerStats(
        stats = ModeStats(
            stats = TestData.stats(battles = 1_000, wins = 520, losses = 480),
            rating = PlayerRating(1_200),
            lastBattleTime = null,
        ),
    )

    private data class ShipRequest(val accountId: Long, val shipId: Long)

    private inner class FakeArenaRepository : ArenaRepository {
        val pollRequests = mutableListOf<Int?>()
        val accountRequests = mutableListOf<String>()
        val accountServers = mutableListOf<GameServer>()
        val shipRequests = mutableListOf<ShipRequest>()
        val playerRequests = mutableListOf<Long>()
        val nameRequests = mutableListOf<Long>()
        var handshakes = 0

        var pollHandler: suspend (Int?) -> ArenaPoll = { ArenaPoll.Unchanged }
        var accountHandler: suspend (String) -> Long? = { accountIds[it] }
        var shipHandler: suspend (ShipRequest) -> ArenaShipStats = { error("not configured") }
        var playerHandler: suspend (Long) -> ArenaPlayerStats = { error("not configured") }
        var nameHandler: suspend (Long) -> ShipInfo? = { null }
        var handshakeHandler: suspend () -> BridgeHello = {
            BridgeHello(
                app = BridgeProtocol.APP_ID,
                protocol = BridgeProtocol.VERSION,
                name = "DESKTOP",
            )
        }

        override suspend fun handshake(pairing: PairingInfo): BridgeHello {
            handshakes += 1
            return handshakeHandler()
        }

        override suspend fun pollArena(pairing: PairingInfo, rev: Int?): ArenaPoll {
            pollRequests += rev
            return pollHandler(rev)
        }

        override suspend fun resolveAccount(nickname: String, server: GameServer): Long? {
            accountRequests += nickname
            accountServers += server
            return accountHandler(nickname)
        }

        override suspend fun shipStats(
            accountId: Long,
            shipId: Long,
            server: GameServer,
            mode: BattleMode,
        ): ArenaShipStats {
            val query = ShipRequest(accountId, shipId)
            shipRequests += query
            return shipHandler(query)
        }

        override suspend fun playerStats(
            accountId: Long,
            server: GameServer,
            mode: BattleMode,
        ): ArenaPlayerStats {
            playerRequests += accountId
            return playerHandler(accountId)
        }

        override suspend fun shipInfo(shipId: Long, server: GameServer): ShipInfo? {
            nameRequests += shipId
            return nameHandler(shipId)
        }

    }

    private class FakePairingStore(initial: PairingInfo?) : PairingStore {
        val state = MutableStateFlow(initial)

        override val pairing: Flow<PairingInfo?> = state

        override suspend fun save(pairing: PairingInfo) {
            state.value = pairing
        }

        override suspend fun setManualRealm(server: GameServer?) {
            val current = state.value ?: return
            state.value = current.copy(manualRealm = server?.apiValue)
        }

        override suspend fun forget() {
            state.value = null
        }
    }

    private class FakeDiscovery : BridgeDiscovery {
        override val bridges: Flow<List<DiscoveredBridge>> =
            MutableStateFlow<List<DiscoveredBridge>>(emptyList())
    }
}
