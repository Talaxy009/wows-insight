package com.talaxy.wowsinsight

import com.talaxy.wowsinsight.data.bridge.ArenaPoll
import com.talaxy.wowsinsight.data.bridge.BridgeApi
import com.talaxy.wowsinsight.data.bridge.BridgeEndpoint
import com.talaxy.wowsinsight.data.bridge.BridgeHello
import com.talaxy.wowsinsight.data.model.ArenaModes
import com.talaxy.wowsinsight.data.model.BattleMode
import com.talaxy.wowsinsight.data.model.GameServer
import com.talaxy.wowsinsight.data.repository.DefaultArenaRepository
import com.talaxy.wowsinsight.data.remote.DefaultYuyukoApi
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import okio.Buffer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The endpoints the arena page adds on top of the existing ones. */
class YuyukoArenaApiTest {
    private val json = Json {
        ignoreUnknownKeys = true
        coerceInputValues = true
        explicitNulls = false
    }

    private val requestBodies = mutableListOf<String>()

    private fun api(status: Int, body: String): DefaultYuyukoApi {
        val client = OkHttpClient.Builder()
            .addInterceptor { chain ->
                requestBodies += Buffer().also { sink -> chain.request().body?.writeTo(sink) }.readUtf8()
                Response.Builder()
                    .request(chain.request())
                    .protocol(Protocol.HTTP_1_1)
                    .code(status)
                    .message("test")
                    .body(body.toResponseBody("application/json".toMediaType()))
                    .build()
            }
            .build()
        return DefaultYuyukoApi(client, json)
    }

    @Test
    fun aShipTheAccountNeverPlayedIsNotAnError() = runBlocking {
        assertNull(
            api(200, """{"code":404,"message":"该战舰数据不存在"}""")
                .shipInfo(1L, 2_000L, GameServer.ASIA),
        )
        assertNull(api(404, "").shipInfo(1L, 2_000L, GameServer.ASIA))
    }

    @Test
    fun aShipInfoAnswerKeepsTheUserTheShipAndTheType() = runBlocking {
        val body = """
            {"code":200,"data":{
              "userInfo":{"accountId":1,"userName":"Yamato","clanInfo":{"tag":"O7","name":"Clan"}},
              "shipInfo":{"shipId":2000,"nameCn":"大和","nameEnglish":"Yamato","level":10,"shipType":"Battleship"},
              "typeInfo":{"PVP":{"battle":true,"prInfo":{"code":2,"value":1500},
                 "battleInfo":{"battleInfo":{"battle":30,"wins":14,"losses":16}}}}
            }}
        """.trimIndent()

        val data = requireNotNull(api(200, body).shipInfo(1L, 2_000L, GameServer.ASIA))

        assertEquals("Yamato", data.userInfo?.userName)
        assertEquals("[O7] Clan", data.userInfo?.clanInfo?.displayName)
        assertEquals("Yamato", data.shipInfo?.nameEnglish)
        assertEquals(10, data.shipInfo?.level)
        val pvp = data.typeInfo?.get("PVP")
        assertEquals(true, pvp?.battle)
        assertEquals(1_500, pvp?.prInfo?.value)
        assertEquals(30, pvp?.stats?.battleInfo?.battle)
    }

    @Test
    fun theEncyclopediaReadsTheShipObject() = runBlocking {
        // The shape of a real answer: `data` is the ship itself.
        val body = """
            {"code":200,"data":{
              "serverType":"WG","server":"asia","shipId":2000,"shipIndexId":"PWSC710",
              "nameCn":"大和","nameCn360":"大和","nameEnglish":"Yamato","nameRu":null,
              "level":10,"levelStr":"X","shipType":"Battleship","country":"Japan",
              "imgSmall":"https://example.invalid/small.png","groupType":"ultimate","dataStatus":0
            }}
        """.trimIndent()

        val meta = api(200, body).encyclopediaShip(2_000L)

        assertEquals("Yamato", meta?.nameEnglish)
        assertEquals(2_000L, meta?.shipId)
        assertEquals(10, meta?.level)
    }

    @Test
    fun anUnreadableEncyclopediaAnswerFallsBackToNull() = runBlocking {
        assertNull(api(200, """{"code":200,"data":{"unexpected":true}}""").encyclopediaShip(2_000L))
        assertNull(api(200, """{"code":200,"data":null}""").encyclopediaShip(2_000L))
        assertNull(api(200, """{"code":404}""").encyclopediaShip(2_000L))
        assertNull(api(500, "<html>").encyclopediaShip(2_000L))
        // No other shape is guessed at: the row keeps the "unknown ship" label.
        assertNull(api(200, """{"code":200,"data":[{"shipId":2000,"nameEnglish":"Yamato"}]}""").encyclopediaShip(2_000L))
    }

    @Test
    fun anArenaNicknameIsSearchedExactlyOnEveryRealm() = runBlocking {
        val body = """{"code":200,"data":[{"accountId":2013760513,"userName":"Talaxy"}]}"""

        GameServer.entries.forEach { server ->
            requestBodies.clear()
            assertEquals(2013760513L, api(200, body).arenaAccount("Talaxy", server))
            assertEquals(
                """{"userName":"Talaxy","one":true,"limit":5}""",
                requestBodies.single(),
            )
        }
    }

    @Test
    fun theExactNicknameWinsOverTheFirstResult() = runBlocking {
        val body = """
            {"code":200,"data":[
              {"accountId":1,"userName":"Talaxy_2"},
              {"accountId":2,"userName":"talaxy"},
              {"accountId":3,"userName":"Talaxy"}
            ]}
        """.trimIndent()

        assertEquals(2L, api(200, body).arenaAccount("Talaxy", GameServer.ASIA))
        assertEquals(1L, api(200, body).arenaAccount("Talaxy_", GameServer.ASIA))
    }

    @Test
    fun anArenaNicknameThatDoesNotExistIsNotAnError() = runBlocking {
        assertNull(api(200, """{"code":200,"data":[]}""").arenaAccount("Nobody", GameServer.ASIA))
        assertNull(api(200, """{"code":404}""").arenaAccount("Nobody", GameServer.ASIA))
        assertNull(api(405, "").arenaAccount("Nobody", GameServer.ASIA))
        assertNull(api(400, """{"code":540,"message":"no"}""").arenaAccount("Nobody", GameServer.CN))
    }

    @Test
    fun anArenaLookupFailureOtherThanNotFoundStillThrows() = runBlocking {
        val failure = runCatching {
            api(200, """{"code":500,"message":"boom"}""").arenaAccount("Nobody", GameServer.ASIA)
        }.exceptionOrNull()
        assertTrue(failure is com.talaxy.wowsinsight.data.remote.ApiException.Api)

        // Code 540 is only the China realm's "not exact" answer.
        val other = runCatching {
            api(200, """{"code":540,"message":"no"}""").arenaAccount("Nobody", GameServer.ASIA)
        }.exceptionOrNull()
        assertTrue(other is com.talaxy.wowsinsight.data.remote.ApiException.Api)
    }

    @Test
    fun namesTheSearchCannotTakeAreNeverSent() = runBlocking {
        val client = api(200, """{"code":200,"data":[{"accountId":1,"userName":"x"}]}""")

        assertNull(client.arenaAccount("", GameServer.ASIA))
        assertNull(client.arenaAccount("   ", GameServer.ASIA))
        assertNull(client.arenaAccount("a", GameServer.ASIA))
        assertNull(client.arenaAccount(" a ", GameServer.ASIA))
        assertNull(client.arenaAccount("a".repeat(51), GameServer.ASIA))
        assertTrue(requestBodies.isEmpty())

        assertEquals(1L, client.arenaAccount("ab", GameServer.ASIA))
        assertEquals(1L, client.arenaAccount("a".repeat(50), GameServer.ASIA))
        assertEquals(2, requestBodies.size)
    }

    @Test
    fun aShipInfoFailureOtherThanNotFoundStillThrows() = runBlocking {
        val failure = runCatching {
            api(200, """{"code":500,"message":"boom"}""").shipInfo(1L, 2_000L, GameServer.ASIA)
        }.exceptionOrNull()

        assertTrue(failure is com.talaxy.wowsinsight.data.remote.ApiException.Api)
    }

    private val unusedBridge = object : BridgeApi {
        override suspend fun hello(endpoint: BridgeEndpoint): BridgeHello = error("unused")
        override suspend fun arena(
            endpoint: BridgeEndpoint,
            token: String,
            rev: Int?,
            waitSeconds: Int,
        ): ArenaPoll = error("unused")
    }

    @Test
    fun anAccountThatHidesItsRecordsIsHiddenNotFailed() = runBlocking {
        listOf(401, 403, 541).forEach { code ->
            val body = """{"code":$code,"message":"账号2008506669隐藏了战绩!","data":null}"""
            val repository = DefaultArenaRepository(unusedBridge, api(200, body))

            val ship = repository.shipStats(2_008_506_669L, 2_000L, GameServer.ASIA, BattleMode.PVP)
            val player = repository.playerStats(2_008_506_669L, GameServer.ASIA, BattleMode.PVP)

            assertTrue("ship $code", ship.isHidden)
            assertNull(ship.stats)
            assertTrue("player $code", player.isHidden)
            assertNull(player.stats)
        }
    }

    @Test
    fun otherEnvelopeErrorsStillFailTheArenaLayers() = runBlocking {
        val repository = DefaultArenaRepository(unusedBridge, api(200, """{"code":500,"message":"boom"}"""))

        val ship = runCatching {
            repository.shipStats(1L, 2_000L, GameServer.ASIA, BattleMode.PVP)
        }.exceptionOrNull()
        val player = runCatching {
            repository.playerStats(1L, GameServer.ASIA, BattleMode.PVP)
        }.exceptionOrNull()

        assertTrue(ship is com.talaxy.wowsinsight.data.remote.ApiException.Api)
        assertTrue(player is com.talaxy.wowsinsight.data.remote.ApiException.Api)
    }

    @Test
    fun rankedShipNumbersAreReadFromRankedSolo() = runBlocking {
        val body = """
            {"code":200,"data":{
              "userInfo":{"accountId":1,"userName":"Yamato"},
              "shipInfo":{"shipId":2000,"nameEnglish":"Yamato","level":10},
              "typeInfo":{
                "PVP":{"battle":true,"prInfo":{"code":2,"value":1500},
                  "battleInfo":{"battleInfo":{"battle":30,"wins":14,"losses":16}}},
                "RANK_SOLO":{"battle":true,"prInfo":{"code":2,"value":2193},
                  "battleInfo":{"battleInfo":{"battle":1,"wins":0,"losses":1}}}
              }
            }}
        """.trimIndent()
        val repository = DefaultArenaRepository(unusedBridge, api(200, body))

        val ship = repository.shipStats(
            1L,
            2_000L,
            GameServer.ASIA,
            ArenaModes.queryMode("ranked"),
        )

        assertEquals(1, ship.stats?.stats?.battleCount)
        assertEquals(2_193, requireNotNull(ship.stats).rating.value)
    }

    @Test
    fun rankedOverallNumbersAreReadFromRankedSolo() = runBlocking {
        val body = """
            {"code":200,"data":{
              "userInfo":{"accountId":1,"userName":"Yamato"},
              "battleTypeInfo":{
                "RANK_SOLO":{"prInfo":{"code":2,"value":1800},
                  "shipInfo":{"battleInfo":{"battle":10,"wins":5,"losses":5}}}
              }
            }}
        """.trimIndent()
        val repository = DefaultArenaRepository(unusedBridge, api(200, body))

        val player = repository.playerStats(
            1L,
            GameServer.ASIA,
            ArenaModes.queryMode("ranked"),
        )

        assertEquals(10, player.stats?.stats?.battleCount)
        assertEquals(1_800, requireNotNull(player.stats).rating.value)
    }
}
