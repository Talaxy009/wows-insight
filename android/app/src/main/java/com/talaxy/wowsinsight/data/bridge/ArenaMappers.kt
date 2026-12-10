package com.talaxy.wowsinsight.data.bridge

import com.talaxy.wowsinsight.data.model.ArenaParticipant
import com.talaxy.wowsinsight.data.model.ArenaRelation
import com.talaxy.wowsinsight.data.model.ArenaRoster
import com.talaxy.wowsinsight.data.model.ArenaRules
import com.talaxy.wowsinsight.data.model.ArenaSide
import com.talaxy.wowsinsight.data.model.ArenaSnapshot
import com.talaxy.wowsinsight.data.model.GameServer
import com.talaxy.wowsinsight.data.model.arenaIdentity
import java.time.Instant
import java.time.OffsetDateTime

/**
 * Turns one bridge snapshot into the domain model.
 *
 * Nothing here throws: a missing field, a `null` or an unexpected type only
 * costs the value it belongs to, and the roster is still shown.
 */
internal fun ArenaSnapshotDto.toArenaSnapshot(): ArenaSnapshot = ArenaSnapshot(
    rev = rev ?: 0,
    // An unknown game state is treated as "not running", which is the safe
    // reading: the roster is then labelled as the previous battle.
    gameRunning = gameRunning ?: false,
    realm = GameServer.fromApi(realm),
    arenaModifiedAt = arenaModifiedAt?.toInstantOrNull(),
    roster = arena.toArenaInfoDto()?.toArenaRoster()?.takeIf { !it.isEmpty },
)

/**
 * Normalises the game file into the two sections of the roster.
 *
 * `relation` `0` / `1` are the player's side and `2` is the enemy; anything else
 * means "self" when the nickname equals the top-level `playerName` and "ally"
 * otherwise. Both land in the same section, so an unrecognised value cannot
 * push a row onto the wrong team.
 */
internal fun ArenaInfoDto.toArenaRoster(): ArenaRoster {
    val participants = vehicles.map { it.toParticipant(playerName) }
    return ArenaRoster(
        identity = arenaIdentity(dateTime, matchGroup, participants),
        matchGroup = matchGroup,
        mapName = mapDisplayName ?: mapName,
        startedAtText = dateTime,
        allies = participants.ofSide(ArenaSide.ALLIES),
        enemies = participants.ofSide(ArenaSide.ENEMIES),
    )
}

private fun List<ArenaParticipant>.ofSide(side: ArenaSide): List<ArenaParticipant> =
    filter { it.side == side }.take(ArenaRules.MAX_ROWS_PER_SIDE)

private fun ArenaVehicleDto.toParticipant(playerName: String?): ArenaParticipant {
    val nickname = name?.takeIf { it.isNotBlank() }
    val relation = when (relation) {
        0 -> ArenaRelation.SELF
        2 -> ArenaRelation.ENEMY
        1 -> ArenaRelation.ALLY
        // Without a relation the nickname decides who is the player; both
        // answers are on the player's side.
        else -> if (nickname != null && nickname == playerName) ArenaRelation.SELF else ArenaRelation.ALLY
    }
    return ArenaParticipant(
        entityId = id ?: 0L,
        nickname = nickname,
        shipId = shipId ?: 0L,
        relation = relation,
    )
}

/** RFC 3339 in UTC, with a numeric offset accepted as well. */
internal fun String.toInstantOrNull(): Instant? = runCatching { Instant.parse(this) }
    .recoverCatching { OffsetDateTime.parse(this).toInstant() }
    .getOrNull()
