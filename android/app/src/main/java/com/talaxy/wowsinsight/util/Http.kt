package com.talaxy.wowsinsight.util

import kotlinx.coroutines.suspendCancellableCoroutine
import okhttp3.Call
import okhttp3.Callback
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import java.io.IOException
import kotlin.coroutines.resume

/** The status and the body of a finished HTTP call. */
internal data class HttpResponse(val status: Int, val body: String)

/**
 * Runs [request] and suspends until it finishes.
 *
 * Cancelling the coroutine cancels the underlying call. [onFailure] maps a
 * transport failure to the error type of the calling API, so each layer keeps
 * its own exception hierarchy.
 */
internal suspend fun OkHttpClient.await(
    request: Request,
    onFailure: (Exception) -> Throwable,
): HttpResponse = suspendCancellableCoroutine { continuation ->
    val call = newCall(request)
    continuation.invokeOnCancellation { call.cancel() }
    call.enqueue(object : Callback {
        override fun onFailure(call: Call, e: IOException) {
            if (!continuation.isCancelled) continuation.resumeWith(Result.failure(onFailure(e)))
        }

        override fun onResponse(call: Call, response: Response) {
            val result = try {
                Result.success(
                    response.use { HttpResponse(status = it.code, body = it.body?.string().orEmpty()) },
                )
            } catch (error: Exception) {
                Result.failure(onFailure(error))
            }
            if (!continuation.isCancelled) continuation.resumeWith(result)
        }
    })
}
