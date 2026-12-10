package com.talaxy.wowsinsight

import com.talaxy.wowsinsight.data.bridge.ArenaInfoDto
import com.talaxy.wowsinsight.data.bridge.ArenaVehicleDto
import com.talaxy.wowsinsight.data.bridge.toArenaRoster
import com.talaxy.wowsinsight.data.model.ArenaModes
import com.talaxy.wowsinsight.data.model.ArenaShipQuery
import com.talaxy.wowsinsight.data.model.BattleMode
import com.talaxy.wowsinsight.data.model.shipQueries
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The battle-type mapping and the per-battle request dedupe. */
class ArenaRulesTest {

    private fun vehicle(id: Long, shipId: Long = 2_000L, relation: Int = 1) =
        ArenaVehicleDto(id = id, name = "P$id", shipId = shipId, relation = relation)

    @Test
    fun knownMatchGroupsMapToTheBattleType() {
        assertEquals(BattleMode.PVP, ArenaModes.modeOf("pvp"))
        assertEquals(BattleMode.RANKED, ArenaModes.modeOf("ranked"))
        assertEquals(BattleMode.COOP, ArenaModes.modeOf("coop"))
        assertEquals(BattleMode.COOP, ArenaModes.modeOf("cooperative"))
        assertEquals(BattleMode.CLAN, ArenaModes.modeOf("clan_battles"))
        assertEquals(BattleMode.OPERATIONS, ArenaModes.modeOf("Operations"))
        assertEquals(BattleMode.RANKED_SOLO, ArenaModes.modeOf("ranked-solo"))
        assertEquals(BattleMode.COOP_DIV3, ArenaModes.modeOf("coopDiv3"))
    }

    @Test
    fun apiCodesAreAcceptedAsMatchGroups() {
        BattleMode.entries.forEach { mode ->
            assertEquals(mode, ArenaModes.modeOf(mode.apiCode))
        }
    }

    @Test
    fun anUnknownMatchGroupIsNotClaimedButStillQueriesRandomBattles() {
        assertNull(ArenaModes.modeOf("synthetic_unknown_mode"))
        assertNull(ArenaModes.modeOf(null))
        assertNull(ArenaModes.modeOf("   "))
        assertEquals(BattleMode.PVP, ArenaModes.queryMode("synthetic_unknown_mode"))
        assertEquals(BattleMode.PVP, ArenaModes.queryMode(null))
        assertEquals(BattleMode.RANKED_SOLO, ArenaModes.queryMode("ranked"))
    }

    @Test
    fun rankedUsesTheSoloBucketAndEverythingElseUsesRandom() {
        // The service has no `ALL` bucket: `PVP` is the random-battle bucket
        // and also the fallback for modes that have no records of their own.
        listOf(
            BattleMode.PVP,
            BattleMode.PVP_SOLO,
            BattleMode.PVP_DIV2,
            BattleMode.PVP_DIV3,
            BattleMode.COOP,
            BattleMode.OPERATIONS,
            BattleMode.CLAN,
            BattleMode.BRAWL,
            BattleMode.RATING,
            null,
        ).forEach { mode ->
            assertEquals("mode $mode", BattleMode.PVP, ArenaModes.statsMode(mode))
        }

        listOf(
            BattleMode.RANKED,
            BattleMode.RANKED_SOLO,
            BattleMode.RANKED_DIV2,
            BattleMode.RANKED_DIV3,
        ).forEach { mode ->
            assertEquals("mode $mode", BattleMode.RANKED_SOLO, ArenaModes.statsMode(mode))
        }

        assertEquals(BattleMode.PVP, ArenaModes.queryMode("pvp"))
        assertEquals(BattleMode.RANKED_SOLO, ArenaModes.queryMode("ranked"))
    }

    @Test
    fun onlyCoopHidesTheEnemyTeam() {
        assertTrue(ArenaModes.hidesEnemyTeam(ArenaModes.modeOf("cooperative")))
        assertTrue(ArenaModes.hidesEnemyTeam(BattleMode.COOP_SOLO))
        assertTrue(ArenaModes.hidesEnemyTeam(BattleMode.COOP_DIV2))
        assertTrue(ArenaModes.hidesEnemyTeam(BattleMode.COOP_DIV3))

        assertFalse(ArenaModes.hidesEnemyTeam(ArenaModes.modeOf("pvp")))
        assertFalse(ArenaModes.hidesEnemyTeam(ArenaModes.modeOf("ranked")))
        assertFalse(ArenaModes.hidesEnemyTeam(ArenaModes.modeOf("Operations")))
        assertFalse(ArenaModes.hidesEnemyTeam(null))
        assertFalse(ArenaModes.hidesEnemyTeam(ArenaModes.modeOf("synthetic_unknown_mode")))
    }

    @Test
    fun modesWithoutTheirOwnStatsNoteThatTheNumbersAreRandom() {
        listOf(
            BattleMode.COOP,
            BattleMode.COOP_SOLO,
            BattleMode.COOP_DIV2,
            BattleMode.COOP_DIV3,
            BattleMode.OPERATIONS,
            BattleMode.CLAN,
            BattleMode.BRAWL,
            BattleMode.RATING,
            BattleMode.RANKED_OLD,
            BattleMode.RANKED_OLD_SOLO,
            BattleMode.RANKED_OLD_DIV2,
            BattleMode.RANKED_OLD_DIV3,
            null,
        ).forEach { mode ->
            assertTrue("mode $mode", ArenaModes.showsRandomStatsNote(mode))
        }

        listOf(
            BattleMode.PVP,
            BattleMode.PVP_SOLO,
            BattleMode.PVP_DIV2,
            BattleMode.PVP_DIV3,
            BattleMode.RANKED,
            BattleMode.RANKED_SOLO,
            BattleMode.RANKED_DIV2,
            BattleMode.RANKED_DIV3,
        ).forEach { mode ->
            assertFalse("mode $mode", ArenaModes.showsRandomStatsNote(mode))
        }
    }

    @Test
    fun hiddenEnemiesAreNotQueried() {
        val roster = ArenaInfoDto(
            vehicles = listOf(
                vehicle(id = 1, shipId = 2_000, relation = 0),
                vehicle(id = 1, shipId = 2_000, relation = 1),
                vehicle(id = 2, shipId = 3_000, relation = 2),
            ),
        ).toArenaRoster()

        assertEquals(listOf(ArenaShipQuery("P1", 2_000)), roster.shipQueries(includeEnemies = false))
        assertEquals(
            listOf(ArenaShipQuery("P1", 2_000), ArenaShipQuery("P2", 3_000)),
            roster.shipQueries(includeEnemies = true),
        )
    }

    @Test
    fun layerOneDeduplicatesByNicknameAndShip() {
        val roster = ArenaInfoDto(
            vehicles = listOf(
                vehicle(id = 1, shipId = 2_000),
                vehicle(id = 1, shipId = 2_000), // same row twice
                vehicle(id = 1, shipId = 3_000), // same nickname, other ship
                vehicle(id = 2, shipId = 2_000),
                vehicle(id = 0, shipId = 900), // bot
            ),
        ).toArenaRoster()

        assertEquals(
            listOf(
                ArenaShipQuery("P1", 2_000),
                ArenaShipQuery("P1", 3_000),
                ArenaShipQuery("P2", 2_000),
            ),
            roster.shipQueries(),
        )
    }

    @Test
    fun aRosterOfBotsHasNothingToQuery() {
        val roster = ArenaInfoDto(vehicles = listOf(vehicle(id = 0, shipId = 900))).toArenaRoster()

        assertEquals(emptyList<ArenaShipQuery>(), roster.shipQueries())
    }
}
