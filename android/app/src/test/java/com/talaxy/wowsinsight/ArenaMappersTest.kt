package com.talaxy.wowsinsight

import com.talaxy.wowsinsight.data.bridge.ArenaInfoDto
import com.talaxy.wowsinsight.data.bridge.ArenaVehicleDto
import com.talaxy.wowsinsight.data.bridge.toArenaRoster
import com.talaxy.wowsinsight.data.model.ArenaRelation
import com.talaxy.wowsinsight.data.model.ArenaRules
import com.talaxy.wowsinsight.data.model.ArenaSide
import com.talaxy.wowsinsight.data.model.ArenaSnapshot
import com.talaxy.wowsinsight.data.model.GameServer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant

class ArenaMappersTest {

    private fun vehicle(
        id: Long? = 1L,
        name: String? = "Player",
        shipId: Long? = 2_000L,
        relation: Int? = 1,
    ) = ArenaVehicleDto(id = id, name = name, shipId = shipId, relation = relation)

    @Test
    fun aMissingRelationUsesTheTopLevelPlayerName() {
        val roster = ArenaInfoDto(
            playerName = "Me",
            vehicles = listOf(
                vehicle(id = 1, name = "Me", relation = null),
                vehicle(id = 2, name = "Someone", relation = null),
                vehicle(id = 3, name = "Foe", relation = null),
            ),
        ).toArenaRoster()

        assertEquals(ArenaRelation.SELF, roster.allies[0].relation)
        assertEquals(ArenaRelation.ALLY, roster.allies[1].relation)
        assertEquals(ArenaRelation.ALLY, roster.allies[2].relation)
        assertTrue(roster.allies.all { it.side == ArenaSide.ALLIES })
    }

    @Test
    fun relationTwoIsTheEnemyAndEverythingElseIsThePlayersSide() {
        val roster = ArenaInfoDto(
            vehicles = listOf(
                vehicle(id = 1, relation = 0),
                vehicle(id = 2, relation = 1),
                vehicle(id = 3, relation = 2),
                vehicle(id = 4, relation = 7),
            ),
        ).toArenaRoster()

        assertEquals(listOf(1L, 2L, 4L), roster.allies.map { it.entityId })
        assertEquals(listOf(3L), roster.enemies.map { it.entityId })
        assertEquals(ArenaRelation.SELF, roster.allies.first().relation)
    }

    @Test
    fun eachSideKeepsAtMostTwelveRowsInFileOrder() {
        val vehicles = (1..15).map { vehicle(id = it.toLong(), relation = 1) } +
            (101..115).map { vehicle(id = it.toLong(), relation = 2) }

        val roster = ArenaInfoDto(vehicles = vehicles).toArenaRoster()

        assertEquals(ArenaRules.MAX_ROWS_PER_SIDE, roster.allies.size)
        assertEquals(ArenaRules.MAX_ROWS_PER_SIDE, roster.enemies.size)
        assertEquals((1L..12L).toList(), roster.allies.map { it.entityId })
        assertEquals((101L..112L).toList(), roster.enemies.map { it.entityId })
    }

    @Test
    fun botsAndMalformedRowsAreListedButNeverQueried() {
        val roster = ArenaInfoDto(
            vehicles = listOf(
                vehicle(id = 5_012_345_678L, shipId = 4_292_818_736L, relation = 1),
                vehicle(id = 0L, name = "Bot_01", shipId = 900L, relation = 1),
                vehicle(id = -1L, name = "Negative", shipId = 4_292_818_736L, relation = 1),
                vehicle(id = null, name = "NoId", shipId = 4_292_818_736L, relation = 1),
                vehicle(id = 5_012_345_679L, shipId = null, relation = 1),
            ),
        ).toArenaRoster()

        assertEquals(5, roster.allies.size)
        assertTrue(roster.allies[0].isQueryable)
        assertFalse(roster.allies[1].isQueryable)
        assertFalse(roster.allies[2].isQueryable)
        assertFalse(roster.allies[3].isQueryable)
        assertFalse(roster.allies[4].isQueryable)
        assertEquals(5_012_345_678L, roster.allies[0].entityId)
        // A ship ID the API rejects must not be requested.
        assertEquals(0L, roster.allies[4].shipId)
    }

    @Test
    fun aRowWithoutANicknameIsNeverQueried() {
        val roster = ArenaInfoDto(
            vehicles = listOf(
                vehicle(name = null),
                vehicle(name = "   "),
                vehicle(name = "Real"),
            ),
        ).toArenaRoster()

        assertEquals(listOf(false, false, true), roster.allies.map { it.isQueryable })
    }

    @Test
    fun theIdentityChangesWithTheDateTheModeAndTheVehicles() {
        fun identity(
            dateTime: String? = "2026-12-07 00:10:00",
            matchGroup: String? = "pvp",
            vehicles: List<ArenaVehicleDto> = listOf(vehicle(id = 1, shipId = 2_000, relation = 1)),
        ) = ArenaInfoDto(
            dateTime = dateTime,
            matchGroup = matchGroup,
            vehicles = vehicles,
        ).toArenaRoster().identity

        val base = identity()
        assertEquals(base, identity())

        assertNotEquals(base, identity(dateTime = "2026-12-07 00:40:00"))
        assertNotEquals(base, identity(matchGroup = "ranked"))
        assertNotEquals(base, identity(dateTime = null))
        assertNotEquals(
            base,
            identity(vehicles = listOf(vehicle(id = 1, shipId = 2_001, relation = 1))),
        )
        assertNotEquals(
            base,
            identity(vehicles = listOf(vehicle(id = 1, shipId = 2_000, relation = 2))),
        )
        // The order of the file is part of the identity.
        assertNotEquals(
            base,
            identity(
                vehicles = listOf(
                    vehicle(id = 2, shipId = 2_000, relation = 1),
                    vehicle(id = 1, shipId = 2_000, relation = 1),
                ),
            ),
        )
    }

    @Test
    fun theSummaryPrefersTheDisplayNameAndKeepsTheDateVerbatim() {
        val roster = ArenaInfoDto(
            mapDisplayName = "Synthetic Shards",
            mapName = "spaces/synthetic_random",
            dateTime = "2026-12-07 00:10:00",
            vehicles = listOf(vehicle()),
        ).toArenaRoster()

        assertEquals("Synthetic Shards", roster.mapName)
        assertEquals("2026-12-07 00:10:00", roster.startedAtText)

        val fallback = ArenaInfoDto(
            mapName = "spaces/synthetic_random",
            vehicles = listOf(vehicle()),
        ).toArenaRoster()
        assertEquals("spaces/synthetic_random", fallback.mapName)
        assertNull(fallback.startedAtText)
    }

    @Test
    fun aBattleIsPreviousWhenTheGameIsNotRunningOrTheFileIsOld() {
        val now = Instant.parse("2026-12-07T00:30:00Z")
        val roster = ArenaInfoDto(vehicles = listOf(vehicle())).toArenaRoster()

        fun snapshot(gameRunning: Boolean, modifiedAt: String?) = ArenaSnapshot(
            rev = 1,
            gameRunning = gameRunning,
            realm = GameServer.ASIA,
            arenaModifiedAt = modifiedAt?.let(Instant::parse),
            roster = roster,
        )

        assertFalse(ArenaRules.isPreviousBattle(snapshot(true, "2026-12-07T00:25:00Z"), now))
        assertTrue(ArenaRules.isPreviousBattle(snapshot(false, "2026-12-07T00:25:00Z"), now))
        assertTrue(ArenaRules.isPreviousBattle(snapshot(true, "2026-12-07T00:10:00Z"), now))
        // Exactly 15 minutes old is still the current battle.
        assertFalse(ArenaRules.isPreviousBattle(snapshot(true, "2026-12-07T00:15:00Z"), now))
        // Without a timestamp only the game state can tell.
        assertFalse(ArenaRules.isPreviousBattle(snapshot(true, null), now))
        assertTrue(ArenaRules.isPreviousBattle(snapshot(false, null), now))
        // No roster means nothing to label.
        assertFalse(
            ArenaRules.isPreviousBattle(
                ArenaSnapshot(1, gameRunning = false, realm = null, arenaModifiedAt = null, roster = null),
                now,
            ),
        )
    }
}
