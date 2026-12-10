package com.talaxy.wowsinsight.data.model

import java.time.Duration
import java.time.Instant

/** Which of the two roster sections a row belongs to. */
enum class ArenaSide { ALLIES, ENEMIES }

/** The `relation` of one `vehicles[]` row of `tempArenaInfo.json`. */
enum class ArenaRelation { SELF, ALLY, ENEMY }

/**
 * One `vehicles[]` row, normalised.
 *
 * [entityId] is the in-battle entity id of the file's `id`, **not** a Wargaming
 * account id: it only keeps rows and the battle fingerprint stable, and is never
 * sent to the API. The account is looked up from [nickname].
 *
 * Missing IDs become `0`, which [isQueryable] treats like a bot: the row is
 * still listed but no request is sent for it.
 */
data class ArenaParticipant(
    val entityId: Long,
    val nickname: String?,
    val shipId: Long,
    val relation: ArenaRelation,
) {
    /** Bots and malformed rows are shown but never queried. */
    val isQueryable: Boolean
        get() = entityId > 0 &&
            shipId >= ArenaRules.MIN_QUERYABLE_SHIP_ID &&
            !nickname.isNullOrBlank() &&
            !ArenaRules.isBotName(nickname)

    val side: ArenaSide
        get() = if (relation == ArenaRelation.ENEMY) ArenaSide.ENEMIES else ArenaSide.ALLIES
}

/**
 * A decoded `tempArenaInfo.json`.
 *
 * [identity] is the fingerprint of the whole file (see [arenaIdentity]); it
 * changes exactly when a new battle starts. The two sections hold at most
 * [ArenaRules.MAX_ROWS_PER_SIDE] rows each, in file order.
 */
data class ArenaRoster(
    val identity: String,
    val matchGroup: String?,
    val mapName: String?,
    /** The opaque `dateTime` of the file, shown verbatim. */
    val startedAtText: String?,
    val allies: List<ArenaParticipant>,
    val enemies: List<ArenaParticipant>,
) {
    val participants: List<ArenaParticipant> get() = allies + enemies

    val isEmpty: Boolean get() = allies.isEmpty() && enemies.isEmpty()
}

/** One `GET /v1/arena` answer of the PC bridge. */
data class ArenaSnapshot(
    val rev: Int,
    val gameRunning: Boolean,
    val realm: GameServer?,
    val arenaModifiedAt: Instant?,
    val roster: ArenaRoster?,
)

/** One layer-1 request: the stats of the account behind [nickname] on one ship. */
data class ArenaShipQuery(val nickname: String, val shipId: Long)

/**
 * The fingerprint of a battle: `dateTime` + `matchGroup` + the ordered list of
 * `(entityId, shipId, relation)`. A different fingerprint means a new battle, so
 * unfinished requests are cancelled and the in-memory dedupe tables are reset.
 */
fun arenaIdentity(
    startedAtText: String?,
    matchGroup: String?,
    participants: List<ArenaParticipant>,
): String = buildString {
    append(startedAtText.orEmpty())
    append('\u0000')
    append(matchGroup.orEmpty())
    append('\u0000')
    participants.forEach { participant ->
        append(participant.entityId)
        append(':')
        append(participant.shipId)
        append(':')
        append(participant.relation.ordinal)
        append(',')
    }
}

/** The rows of the roster that still need a request, deduplicated per battle. */
fun ArenaRoster.shipQueries(includeEnemies: Boolean = true): List<ArenaShipQuery> =
    (if (includeEnemies) participants else allies).filter { it.isQueryable }
        .map { ArenaShipQuery(requireNotNull(it.nickname), it.shipId) }
        .distinctBy { it.nickname.lowercase() to it.shipId }

/** Client-side rules that both platforms must agree on. */
object ArenaRules {
    const val MAX_ROWS_PER_SIDE = 12

    /** Below this the API answers with an error envelope; bots use these IDs. */
    const val MIN_QUERYABLE_SHIP_ID = 1_000L

    /**
     * The game names co-op bots `:Name:` (colons around the name) and gives them
     * real ship IDs, so the ID alone does not tell them from players; the API
     * rejects such names as invalid.
     */
    fun isBotName(nickname: String?): Boolean =
        nickname != null && nickname.length > 2 && nickname.startsWith(':') && nickname.endsWith(':')

    /** A file older than this while the game is not running is a finished battle. */
    val PREVIOUS_BATTLE_AGE: Duration = Duration.ofMinutes(15)

    fun isPreviousBattle(snapshot: ArenaSnapshot, now: Instant): Boolean {
        if (snapshot.roster == null) return false
        if (!snapshot.gameRunning) return true
        val modifiedAt = snapshot.arenaModifiedAt ?: return false
        return modifiedAt.isBefore(now.minus(PREVIOUS_BATTLE_AGE))
    }
}

/**
 * Maps the `matchGroup` of the game file to the battle type whose stats the
 * rows show, so the rating matches the battle being played.
 *
 * A group that cannot be mapped returns `null`: the rows are then filled from
 * `PVP` ([queryMode]) but the UI does not claim a battle type.
 */
object ArenaModes {
    fun modeOf(matchGroup: String?): BattleMode? {
        val normalized = normalize(matchGroup) ?: return null
        ALIASES[normalized]?.let { return it }
        return BattleMode.fromApi(normalized.uppercase())
    }

    /**
     * The type used for requests: ranked is `RANK_SOLO`, everything else
     * (random, co-op, other modes and an unnamed `matchGroup`) is `PVP`.
     */
    fun queryMode(matchGroup: String?): BattleMode = statsMode(modeOf(matchGroup))

    /**
     * The battle type whose numbers the arena rows show.
     *
     * The service keys the arena numbers by [BattleMode.PVP] (random battles)
     * and [BattleMode.RANKED_SOLO] (ranked); there is no `ALL` / overall bucket.
     * Ranked uses `RANK_SOLO`; random and every other mode use `PVP`.
     */
    fun statsMode(mode: BattleMode?): BattleMode = when (mode) {
        BattleMode.RANKED, BattleMode.RANKED_SOLO,
        BattleMode.RANKED_DIV2, BattleMode.RANKED_DIV3 -> BattleMode.RANKED_SOLO

        else -> BattleMode.PVP
    }

    /**
     * Whether the summary should note that the numbers are random-battle numbers:
     * true for every mode outside the random and current-ranked families (co-op,
     * operations, clan, brawl, old ranked and an unknown mode).
     */
    fun showsRandomStatsNote(mode: BattleMode?): Boolean =
        mode == null || mode !in MODES_WITH_OWN_STATS

    /**
     * Co-op ("联合作战") fights the player's team against bots, so the enemy half
     * of the file is only AI names: the page shows the player's side and hides
     * the enemy section, and no request is made for those rows. An unknown
     * `matchGroup` is not hidden — it might be any mode.
     */
    fun hidesEnemyTeam(mode: BattleMode?): Boolean = when (mode) {
        BattleMode.COOP, BattleMode.COOP_SOLO, BattleMode.COOP_DIV2, BattleMode.COOP_DIV3 -> true
        else -> false
    }

    /** The modes whose stats are the mode's own: the random and current-ranked families. */
    private val MODES_WITH_OWN_STATS = setOf(
        BattleMode.PVP, BattleMode.PVP_SOLO,
        BattleMode.PVP_DIV2, BattleMode.PVP_DIV3,
        BattleMode.RANKED, BattleMode.RANKED_SOLO,
        BattleMode.RANKED_DIV2, BattleMode.RANKED_DIV3,
    )

    private fun normalize(value: String?): String? =
        value?.filter { it.isLetterOrDigit() }?.lowercase()?.takeIf { it.isNotEmpty() }

    private val ALIASES: Map<String, BattleMode> = buildMap {
        // The API codes themselves, so a `matchGroup` that already uses one works.
        BattleMode.entries.forEach { put(normalize(it.apiCode)!!, it) }
        // Names the game client writes into the file.
        put("random", BattleMode.PVP)
        put("randombattle", BattleMode.PVP)
        put("ranked", BattleMode.RANKED)
        put("rankedsolo", BattleMode.RANKED_SOLO)
        put("rankeddiv2", BattleMode.RANKED_DIV2)
        put("rankeddiv3", BattleMode.RANKED_DIV3)
        put("rankedold", BattleMode.RANKED_OLD)
        put("rankedoldsolo", BattleMode.RANKED_OLD_SOLO)
        put("rankedolddiv2", BattleMode.RANKED_OLD_DIV2)
        put("rankedolddiv3", BattleMode.RANKED_OLD_DIV3)
        put("clanbattles", BattleMode.CLAN)
        put("operations", BattleMode.OPERATIONS)
        put("operation", BattleMode.OPERATIONS)
        put("coop", BattleMode.COOP)
        // What the game writes for the co-op mode (real file).
        put("cooperative", BattleMode.COOP)
        put("coopsolo", BattleMode.COOP_SOLO)
        put("coopdiv2", BattleMode.COOP_DIV2)
        put("coopdiv3", BattleMode.COOP_DIV3)
        put("ratingsolo", BattleMode.RATING_SOLO)
        put("ratingdiv", BattleMode.RATING_DIV)
    }
}
