package com.talaxy.wowsinsight.data.bridge

import com.talaxy.wowsinsight.data.model.ArenaSnapshot
import com.talaxy.wowsinsight.util.HttpResponse
import com.talaxy.wowsinsight.util.await
import kotlinx.serialization.json.Json
import okhttp3.HttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import java.net.Proxy
import java.util.concurrent.TimeUnit

/** A failure of the PC bridge; the arena page turns each into its own copy. */
sealed class BridgeException : Exception() {
    data object Unauthorized : BridgeException()
    data object RateLimited : BridgeException()
    data object Incompatible : BridgeException()
    data object Network : BridgeException()
    data object Decoding : BridgeException()
    data class Http(val code: Int) : BridgeException()
}

/** One candidate address of a paired PC; several are tried in order. */
data class BridgeEndpoint(val host: String, val port: Int)

/** `GET /v1/hello`, with the protocol version this client speaks. */
data class BridgeHello(
    val app: String,
    val protocol: Int,
    val name: String?,
)

/** The identity and protocol version the client expects from a bridge. */
object BridgeProtocol {
    const val APP_ID = "wows-insight-bridge"
    const val VERSION = 1

    fun isCompatible(hello: BridgeHello): Boolean =
        hello.app == APP_ID && hello.protocol == VERSION
}

/** The outcome of one long-poll request. */
sealed interface ArenaPoll {
    /** `200`: a snapshot whose `rev` differs from the requested one. */
    data class Snapshot(val snapshot: ArenaSnapshot) : ArenaPoll

    /** `204`: nothing changed before the wait expired; poll again immediately. */
    data object Unchanged : ArenaPoll
}

/** The bridge endpoints the arena page depends on. */
interface BridgeApi {
    suspend fun hello(endpoint: BridgeEndpoint): BridgeHello
    suspend fun arena(
        endpoint: BridgeEndpoint,
        token: String,
        rev: Int?,
        waitSeconds: Int,
    ): ArenaPoll
}

/**
 * Talks to the PC bridge over long polling.
 *
 * The URL scheme is decided per host by [CleartextGuard], and the read timeout
 * is always longer than the requested `wait` so a healthy long poll is never
 * cut short. Cancelling the coroutine cancels the underlying OkHttp call.
 */
class DefaultBridgeApi(
    private val client: OkHttpClient,
    private val json: Json,
) : BridgeApi {

    override suspend fun hello(endpoint: BridgeEndpoint): BridgeHello {
        val response = execute(
            endpoint = endpoint,
            path = "v1/hello",
            token = null,
            query = emptyList(),
            waitSeconds = 0,
        )
        if (response.status != 200) throw BridgeException.Http(response.status)
        val dto = decode<BridgeHelloDto>(response.body)
        return BridgeHello(
            app = dto.app.orEmpty(),
            protocol = dto.protocol ?: 0,
            name = dto.name,
        )
    }

    override suspend fun arena(
        endpoint: BridgeEndpoint,
        token: String,
        rev: Int?,
        waitSeconds: Int,
    ): ArenaPoll {
        val query = buildList {
            rev?.let { add("rev" to it.toString()) }
            add("wait" to waitSeconds.coerceIn(0, MAX_WAIT_SECONDS).toString())
        }
        val response = execute(endpoint, path = "v1/arena", token = token, query = query, waitSeconds = waitSeconds)
        return when (response.status) {
            204 -> ArenaPoll.Unchanged
            200 -> {
                val dto = decode<ArenaSnapshotDto>(response.body)
                // A bridge that names a different protocol version cannot be
                // read; an absent version is tolerated.
                if (dto.protocol != null && dto.protocol != BridgeProtocol.VERSION) {
                    throw BridgeException.Incompatible
                }
                ArenaPoll.Snapshot(dto.toArenaSnapshot())
            }

            401 -> throw BridgeException.Unauthorized
            429 -> throw BridgeException.RateLimited
            else -> throw BridgeException.Http(response.status)
        }
    }

    private inline fun <reified T> decode(body: String): T = try {
        json.decodeFromString<T>(body)
    } catch (failure: Exception) {
        throw BridgeException.Decoding
    }

    private suspend fun execute(
        endpoint: BridgeEndpoint,
        path: String,
        token: String?,
        query: List<Pair<String, String>>,
        waitSeconds: Int,
    ): HttpResponse {
        val request = Request.Builder()
            .url(url(endpoint, path, query))
            .header("Accept", "application/json")
            .apply { if (!token.isNullOrBlank()) header("Authorization", "Bearer $token") }
            .get()
            .build()
        // The bridge holds the response for up to `wait` seconds, so the
        // timeouts have to outlive it. It is on the local network, so the
        // request never goes through a proxy configured on the phone.
        val timedClient = client.newBuilder()
            .proxy(Proxy.NO_PROXY)
            .readTimeout(waitSeconds + READ_TIMEOUT_MARGIN_SECONDS, TimeUnit.SECONDS)
            .callTimeout(waitSeconds + READ_TIMEOUT_MARGIN_SECONDS + CALL_TIMEOUT_MARGIN_SECONDS, TimeUnit.SECONDS)
            .build()
        return timedClient.await(request) { BridgeException.Network }
    }

    /**
     * The scheme is chosen by the guard: `http` only for a private literal or a
     * `.local` name, `https` for everything else.
     */
    private fun url(
        endpoint: BridgeEndpoint,
        path: String,
        query: List<Pair<String, String>>,
    ): HttpUrl = HttpUrl.Builder()
        .scheme(if (CleartextGuard.allowsCleartext(endpoint.host)) "http" else "https")
        .host(endpoint.host)
        .port(endpoint.port)
        .addPathSegments(path)
        .apply { query.forEach { (name, value) -> addQueryParameter(name, value) } }
        .build()

    private companion object {
        const val MAX_WAIT_SECONDS = 30
        const val READ_TIMEOUT_MARGIN_SECONDS = 10L
        const val CALL_TIMEOUT_MARGIN_SECONDS = 10L
    }
}
