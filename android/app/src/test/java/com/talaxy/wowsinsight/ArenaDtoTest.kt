package com.talaxy.wowsinsight

import com.talaxy.wowsinsight.data.bridge.ArenaSnapshotDto
import com.talaxy.wowsinsight.data.bridge.toArenaInfoDto
import com.talaxy.wowsinsight.data.bridge.toArenaSnapshot
import com.talaxy.wowsinsight.data.model.ArenaModes
import com.talaxy.wowsinsight.data.model.ArenaRelation
import com.talaxy.wowsinsight.data.model.ArenaSide
import com.talaxy.wowsinsight.data.model.BattleMode
import com.talaxy.wowsinsight.data.model.shipQueries
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** The game file is forwarded verbatim, so decoding has to survive anything. */
class ArenaDtoTest {
    private val json = Json {
        ignoreUnknownKeys = true
        coerceInputValues = true
        explicitNulls = false
    }

    private fun snapshot(body: String): ArenaSnapshotDto = json.decodeFromString(body)

    @Test
    fun anEmptyObjectDecodesWithoutLosingTheSnapshot() {
        val decoded = snapshot("{}").toArenaSnapshot()

        assertEquals(0, decoded.rev)
        assertFalse(decoded.gameRunning)
        assertNull(decoded.realm)
        assertNull(decoded.arenaModifiedAt)
        assertNull(decoded.roster)
    }

    @Test
    fun nullFieldsAndUnknownKeysAreIgnored() {
        val decoded = snapshot(
            """
            {
              "protocol": 1,
              "rev": 7,
              "gameRunning": true,
              "realm": "asia",
              "arenaModifiedAt": "2026-12-07T00:00:00Z",
              "somethingNew": {"a": 1},
              "arena": {
                "matchGroup": null,
                "mapDisplayName": null,
                "dateTime": null,
                "playerName": null,
                "unknownTopLevel": [1, 2, 3],
                "vehicles": [
                  {"id": 1, "name": null, "shipId": 2000, "relation": null, "extra": true}
                ]
              }
            }
            """.trimIndent(),
        ).toArenaSnapshot()

        assertEquals(7, decoded.rev)
        assertTrue(decoded.gameRunning)
        assertEquals("asia", decoded.realm?.apiValue)
        val roster = requireNotNull(decoded.roster)
        assertNull(roster.matchGroup)
        assertNull(roster.mapName)
        assertNull(roster.startedAtText)
        assertEquals(1, roster.allies.size)
        assertNull(roster.allies.single().nickname)
    }

    @Test
    fun idsAboveIntMaxStaySixtyFourBit() {
        val decoded = snapshot(
            """
            {"arena": {"vehicles": [
              {"id": 9223372036854775807, "name": "Big", "shipId": 4292818736, "relation": 2}
            ]}}
            """.trimIndent(),
        ).toArenaSnapshot()

        val participant = requireNotNull(decoded.roster).enemies.single()
        assertEquals(Long.MAX_VALUE, participant.entityId)
        assertEquals(4_292_818_736L, participant.shipId)
    }

    @Test
    fun anArenaOfTheWrongTypeIsSimplyNoBattle() {
        assertNull(snapshot("""{"arena": "not an object"}""").toArenaSnapshot().roster)
        assertNull(snapshot("""{"arena": null}""").toArenaSnapshot().roster)
        assertNull(snapshot("""{"arena": 12}""").toArenaSnapshot().roster)
    }

    @Test
    fun oneUnreadableRowDoesNotDropTheRoster() {
        val decoded = snapshot(
            """
            {"arena": {"vehicles": [
              {"id": "5012345678", "name": "NumericString", "shipId": 4292818736, "relation": 1},
              "not an object",
              {"id": null, "name": "NoId", "shipId": 900, "relation": 2},
              {"id": 5012345800, "shipId": 3553054192, "relation": "2"}
            ]}}
            """.trimIndent(),
        ).toArenaSnapshot()

        val roster = requireNotNull(decoded.roster)
        assertEquals(1, roster.allies.size)
        assertEquals(2, roster.enemies.size)
        assertEquals(5_012_345_678L, roster.allies.first().entityId)
        // The row without an ID is still listed, as a bot.
        assertEquals(0L, roster.enemies.first().entityId)
        assertFalse(roster.enemies.first().isQueryable)
        assertEquals(5_012_345_800L, roster.enemies.last().entityId)
    }

    @Test
    fun anEmptyVehicleListIsNoBattle() {
        assertNull(snapshot("""{"arena": {"vehicles": []}}""").toArenaSnapshot().roster)
        assertNull(snapshot("""{"arena": {}}""").toArenaSnapshot().roster)
    }

    @Test
    fun vehiclesThatAreNotAListAreIgnored() {
        val info = json.parseToJsonElement("""{"vehicles": {"id": 1}}""").toArenaInfoDto()

        assertEquals(0, requireNotNull(info).vehicles.size)
    }

    @Test
    fun aRealCapturedFileKeepsEntityIdsOutOfTheAccountIds() {
        // Gradle runs unit tests from the module directory.
        val file = File("../../pc/fixtures/real-asia-random.json")
        val arena = json.parseToJsonElement(file.readText())
        assertEquals(24, requireNotNull(arena.toArenaInfoDto()).vehicles.size)
        val roster = requireNotNull(snapshot("""{"arena": $arena}""").toArenaSnapshot().roster)

        assertEquals("pvp", roster.matchGroup)
        // relation 0 (self) and 1 sit on the player's side, 2 is the enemy.
        assertEquals(12, roster.allies.size)
        assertEquals(12, roster.enemies.size)
        assertEquals(1, roster.allies.count { it.relation == ArenaRelation.SELF })
        assertEquals(11, roster.allies.count { it.relation == ArenaRelation.ALLY })
        assertTrue(roster.enemies.all { it.relation == ArenaRelation.ENEMY })
        assertTrue(roster.participants.all { it.isQueryable })
        assertEquals(24, roster.shipQueries().size)

        val self = roster.allies.single { it.relation == ArenaRelation.SELF }
        assertEquals("Talaxy", self.nickname)
        assertEquals(537_262_845L, self.entityId)
        assertEquals(3_550_393_648L, self.shipId)
        assertEquals(ArenaSide.ALLIES, self.side)
    }

    @Test
    fun aRealCoopFileMarksTheColonNamedBotsAsNotQueryable() {
        val file = File("../../pc/fixtures/real-asia-coop.json")
        val arena = json.parseToJsonElement(file.readText())
        val roster = requireNotNull(snapshot("""{"arena": $arena}""").toArenaSnapshot().roster)

        // 9 v 9: the enemies are all bots named `:Name:`, with real ship IDs.
        assertEquals("cooperative", roster.matchGroup)
        assertEquals(BattleMode.COOP, ArenaModes.modeOf(roster.matchGroup))
        assertEquals(9, roster.allies.size)
        assertEquals(9, roster.enemies.size)
        assertTrue(roster.enemies.none { it.isQueryable })
        assertTrue(roster.allies.all { it.isQueryable })
        // Only the human players are searched (the bots' ships repeat the humans').
        assertEquals(9, roster.shipQueries().size)
    }

    @Test
    fun aRealRankedFileMapsToTheRankedFamily() {
        val file = File("../../pc/fixtures/real-asia-ranked.json")
        val arena = json.parseToJsonElement(file.readText())
        val roster = requireNotNull(snapshot("""{"arena": $arena}""").toArenaSnapshot().roster)

        // 7 v 7, `matchGroup` only names the family; the numbers live under
        // RANK_SOLO, and there is no `ALL` / overall bucket in the service.
        assertEquals("ranked", roster.matchGroup)
        assertEquals(BattleMode.RANKED, ArenaModes.modeOf(roster.matchGroup))
        assertEquals(BattleMode.RANKED_SOLO, ArenaModes.queryMode(roster.matchGroup))
        assertEquals(7, roster.allies.size)
        assertEquals(7, roster.enemies.size)
        assertTrue(roster.participants.all { it.isQueryable })
        assertEquals(14, roster.shipQueries().size)
    }
}
