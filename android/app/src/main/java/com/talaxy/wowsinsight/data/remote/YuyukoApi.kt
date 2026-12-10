package com.talaxy.wowsinsight.data.remote

import com.talaxy.wowsinsight.data.model.AccountOverview
import com.talaxy.wowsinsight.data.model.DailyStats
import com.talaxy.wowsinsight.data.model.GameServer
import com.talaxy.wowsinsight.data.model.PlayerSummary
import com.talaxy.wowsinsight.data.model.ShipNameLanguage
import com.talaxy.wowsinsight.data.model.ShipStat
import com.talaxy.wowsinsight.util.await
import com.talaxy.wowsinsight.util.runCatchingCancellable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.time.ZoneId

/** A user-facing failure of the Yuyuko API. */
sealed class ApiException(message: String? = null) : Exception(message) {
    data class Http(val code: Int) : ApiException("HTTP $code")
    data object NotFound : ApiException("Not found")
    data class Api(val code: Int, val serverMessage: String?) : ApiException(serverMessage)
    data object MissingData : ApiException("Missing data")
    data class Decoding(val detail: String) : ApiException(detail)
    data class Network(val detail: String?) : ApiException(detail)
}

/** The public API surface the screens depend on. */
interface YuyukoApi {
    suspend fun searchPlayers(query: String, server: GameServer): List<PlayerSummary>
    suspend fun accountOverview(accountId: Long, server: GameServer): AccountOverview
    suspend fun recentDays(accountId: Long, server: GameServer): List<DailyStats>
    suspend fun shipStats(accountId: Long, server: GameServer): List<ShipStat>

    /**
     * `account/ship/info`: the light per-ship request of the arena page.
     *
     * `null` means the account never played this ship (envelope `code 404` or
     * HTTP 404), which is not an error.
     */
    suspend fun shipInfo(
        accountId: Long,
        shipId: Long,
        server: GameServer,
    ): YuyukoShipInfoData?

    /** `encyclopedia/ship/info`; `null` when the answer cannot be read. */
    suspend fun encyclopediaShip(shipId: Long): YuyukoShipMeta?

    /**
     * Resolves the account behind an in-battle nickname with an exact-name search
     * (`one = true` on every realm).
     *
     * Prefers the result whose name equals [nickname] ignoring case, else the
     * first one. `null` means "not found": no result, HTTP / envelope 404 / 405,
     * the China realm's `code 540`, or a name the search cannot take.
     */
    suspend fun arenaAccount(nickname: String, server: GameServer): Long?
}

/**
 * A small OkHttp + kotlinx.serialization wrapper around the Yuyuko API.
 *
 * Only `/public/…` endpoints are used, so no credentials are involved. Calls are
 * cancellable: cancelling the coroutine cancels the underlying HTTP call.
 */
class DefaultYuyukoApi(
    private val client: OkHttpClient,
    private val json: Json,
    private val zoneId: ZoneId = ZoneId.systemDefault(),
) : YuyukoApi {

    override suspend fun searchPlayers(
        query: String,
        server: GameServer,
    ): List<PlayerSummary> {
        return searchUsers(query, server, one = server.usesExactSearch, limit = SEARCH_LIMIT)
            .map { PlayerSummary(it.accountId, it.userName) }
    }

    override suspend fun arenaAccount(nickname: String, server: GameServer): Long? {
        val name = nickname.trim()
        if (name.length !in ARENA_NAME_LENGTH) return null
        val users = searchUsers(name, server, one = true, limit = ARENA_SEARCH_LIMIT)
        val match = users.firstOrNull { it.userName.equals(name, ignoreCase = true) }
            ?: users.firstOrNull()
        return match?.accountId
    }

    private suspend fun searchUsers(
        userName: String,
        server: GameServer,
        one: Boolean,
        limit: Int,
    ): List<YuyukoSearchUser> {
        val body = json.encodeToString(YuyukoSearchRequest(userName = userName, one = one, limit = limit))
        return try {
            post(path = "public/wows/account/search/${server.apiValue}/user", body = body)
        } catch (_: ApiException.NotFound) {
            emptyList()
        } catch (error: ApiException.Api) {
            // The China realm reports a partial nickname as a 540 envelope.
            if (server.usesExactSearch && error.code == 540) return emptyList()
            throw error
        }
    }

    override suspend fun accountOverview(
        accountId: Long,
        server: GameServer,
    ): AccountOverview {
        val data: YuyukoUserInfoData = get(
            path = "public/wows/account/user/info2",
            query = accountQuery(accountId, server),
        )
        return data.toAccountOverview(
            fallbackAccountId = accountId,
            language = ShipNameLanguage.current(),
            server = server,
        )
    }

    override suspend fun recentDays(
        accountId: Long,
        server: GameServer,
    ): List<DailyStats> {
        // The service answers 412 until it has a record for the account. Every
        // failure means "no trend to draw"; the player page still loads without
        // the chart.
        val data: YuyukoRecentDaysData = runCatchingCancellable<YuyukoRecentDaysData> {
            get(
                path = "public/wows/account/day/list/info",
                query = accountQuery(accountId, server),
            )
        }.getOrElse { return emptyList() }

        return data.recentInfo.orEmpty()
            .mapNotNull { it.toDailyStats(zoneId) }
            .sortedBy { it.recordedAt }
    }

    override suspend fun shipStats(
        accountId: Long,
        server: GameServer,
    ): List<ShipStat> {
        val data: YuyukoShipListData = get(
            path = "public/wows/account/ship/info/list",
            query = accountQuery(accountId, server),
        )
        val language = ShipNameLanguage.current()
        return data.shipInfo.orEmpty().mapNotNull { entry ->
            val meta = entry.shipInfo ?: return@mapNotNull null
            val shipId = meta.shipId ?: return@mapNotNull null
            ShipStat(
                ship = meta.toShipInfo(language, server, fallbackShipId = shipId),
                modes = entry.typeInfo?.toModeStats().orEmpty(),
            )
        }
    }

    override suspend fun shipInfo(
        accountId: Long,
        shipId: Long,
        server: GameServer,
    ): YuyukoShipInfoData? = try {
        get(
            path = "public/wows/account/ship/info",
            query = accountQuery(accountId, server) + ("shipId" to shipId.toString()),
        )
    } catch (_: ApiException.NotFound) {
        // The account never played this ship; the row shows "no stats".
        null
    }

    override suspend fun encyclopediaShip(shipId: Long): YuyukoShipMeta? =
        runCatchingCancellable<YuyukoShipMeta> {
            get(
                path = "public/wows/encyclopedia/ship/info",
                query = listOf("shipId" to shipId.toString()),
            )
        }.getOrNull()?.takeIf { it.hasName }

    // --- Transport ---
    private suspend inline fun <reified T> get(
        path: String,
        query: List<Pair<String, String>> = emptyList(),
    ): T = request<T>(requestBuilder(path, query).get().build())

    private suspend inline fun <reified T> post(
        path: String,
        body: String,
    ): T = request<T>(
        requestBuilder(path).post(body.toRequestBody(JSON_MEDIA_TYPE)).build(),
    )

    /** Every call carries the same headers, so they are only written once. */
    private fun requestBuilder(
        path: String,
        query: List<Pair<String, String>> = emptyList(),
    ): Request.Builder {
        val url = BASE_URL.toHttpUrl().newBuilder().addPathSegments(path).apply {
            query.forEach { (name, value) -> addQueryParameter(name, value) }
        }
        return Request.Builder()
            .url(url.build())
            .header("Accept", "application/json")
            .header("Yuyuko-Client-Type", CLIENT_TYPE)
    }

    private suspend inline fun <reified T> request(httpRequest: Request): T {
        val response = client.await(httpRequest) { ApiException.Network(it.message) }
        if (response.status == 404 || response.status == 405) throw ApiException.NotFound

        val isSuccessful = response.status in 200..299
        val envelope = try {
            json.decodeFromString<YuyukoEnvelope<T>>(response.body)
        } catch (failure: Exception) {
            if (!isSuccessful) throw ApiException.Http(response.status)
            throw ApiException.Decoding("${failure.message}: ${response.body.take(300)}")
        }

        if (envelope.code == 404 || envelope.code == 405) throw ApiException.NotFound
        if (envelope.code != 200) throw ApiException.Api(envelope.code, envelope.message)
        if (!isSuccessful) throw ApiException.Http(response.status)
        return envelope.data ?: throw ApiException.MissingData
    }

    private fun accountQuery(accountId: Long, server: GameServer): List<Pair<String, String>> =
        listOf(
            "server" to server.apiValue,
            "accountId" to accountId.toString(),
        )

    private companion object {
        const val BASE_URL = "https://v3-api.wows.shinoaki.com"
        const val CLIENT_TYPE = "APP;WoWsInsight;1.0"
        const val SEARCH_LIMIT = 25
        const val ARENA_SEARCH_LIMIT = 5
        val ARENA_NAME_LENGTH = 2..50
        val JSON_MEDIA_TYPE = "application/json".toMediaType()
    }
}
