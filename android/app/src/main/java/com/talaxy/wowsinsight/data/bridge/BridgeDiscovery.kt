package com.talaxy.wowsinsight.data.bridge

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import androidx.annotation.RequiresApi
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import java.net.Inet4Address
import kotlin.coroutines.resume

/** A bridge advertised over mDNS. The TXT record never carries the pairing key. */
data class DiscoveredBridge(
    val instanceName: String,
    val host: String?,
    val port: Int,
    val name: String?,
)

/** Finds the bridges on the local network. */
interface BridgeDiscovery {
    val bridges: Flow<List<DiscoveredBridge>>
}

/**
 * Browses `_wowsinsight._tcp.local.` with [NsdManager].
 *
 * `NsdManager` only resolves one service at a time on older releases, so the
 * found services are queued and resolved one after another. Discovery needs no
 * permission beyond the `INTERNET` the app already has.
 */
class NsdBridgeDiscovery(context: Context) : BridgeDiscovery {

    private val nsdManager = context.applicationContext
        .getSystemService(Context.NSD_SERVICE) as NsdManager

    override val bridges: Flow<List<DiscoveredBridge>> = callbackFlow {
        // NsdManager calls the listener on its own thread; everything that
        // touches `found` runs in `worker`, so the map never has two writers.
        val events = Channel<DiscoveryEvent>(Channel.UNLIMITED)

        val worker = launch {
            val found = LinkedHashMap<String, DiscoveredBridge>()
            for (event in events) {
                when (event) {
                    is DiscoveryEvent.Found -> {
                        val resolved = nsdManager.resolve(event.service) ?: continue
                        val bridge = resolved.toDiscoveredBridge() ?: continue
                        found[event.service.serviceName ?: bridge.instanceName] = bridge
                    }
                    is DiscoveryEvent.Lost -> found.remove(event.service.serviceName)
                }
                trySend(found.values.toList())
            }
        }

        val listener = object : NsdManager.DiscoveryListener {
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                close()
            }

            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) = Unit

            override fun onDiscoveryStarted(serviceType: String) = Unit

            override fun onDiscoveryStopped(serviceType: String) = Unit

            override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                events.trySend(DiscoveryEvent.Found(serviceInfo))
            }

            override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                events.trySend(DiscoveryEvent.Lost(serviceInfo))
            }
        }

        nsdManager.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, listener)

        awaitClose {
            worker.cancel()
            events.close()
            runCatching { nsdManager.stopServiceDiscovery(listener) }
        }
    }

    private sealed interface DiscoveryEvent {
        data class Found(val service: NsdServiceInfo) : DiscoveryEvent
        data class Lost(val service: NsdServiceInfo) : DiscoveryEvent
    }

    private suspend fun NsdManager.resolve(service: NsdServiceInfo): NsdServiceInfo? =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            resolveWithCallback(service)
        } else {
            resolveLegacy(service)
        }

    /**
     * Before API 34 only one resolution may be active per app, and it cannot be
     * cancelled: a resolution left over from a closed sheet makes the next one
     * fail with `FAILURE_ALREADY_ACTIVE`, so that failure is retried.
     */
    private suspend fun NsdManager.resolveLegacy(service: NsdServiceInfo): NsdServiceInfo? {
        repeat(RESOLVE_ATTEMPTS) {
            var errorCode = 0
            val resolved = suspendCancellableCoroutine { continuation ->
                val listener = object : NsdManager.ResolveListener {
                    override fun onResolveFailed(serviceInfo: NsdServiceInfo, code: Int) {
                        errorCode = code
                        if (continuation.isActive) continuation.resume(null)
                    }

                    override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
                        if (continuation.isActive) continuation.resume(serviceInfo)
                    }
                }
                @Suppress("DEPRECATION")
                resolveService(service, listener)
            }
            if (resolved != null) return resolved
            if (errorCode != NsdManager.FAILURE_ALREADY_ACTIVE) return null
            delay(RESOLVE_RETRY_DELAY_MS)
        }
        return null
    }

    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private suspend fun NsdManager.resolveWithCallback(service: NsdServiceInfo): NsdServiceInfo? {
        var registered: NsdManager.ServiceInfoCallback? = null
        try {
            return suspendCancellableCoroutine { continuation ->
                val callback = object : NsdManager.ServiceInfoCallback {
                    override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) {
                        if (continuation.isActive) continuation.resume(null)
                    }

                    override fun onServiceUpdated(serviceInfo: NsdServiceInfo) {
                        if (continuation.isActive) continuation.resume(serviceInfo)
                    }

                    override fun onServiceLost() {
                        if (continuation.isActive) continuation.resume(null)
                    }

                    override fun onServiceInfoCallbackUnregistered() = Unit
                }
                registered = callback
                registerServiceInfoCallback(service, Runnable::run, callback)
            }
        } finally {
            // Also runs when the sheet closes mid-resolve, so nothing stays registered.
            registered?.let { runCatching { unregisterServiceInfoCallback(it) } }
        }
    }

    private fun NsdServiceInfo.toDiscoveredBridge(): DiscoveredBridge? {
        val port = port.takeIf { it > 0 } ?: return null
        return DiscoveredBridge(
            instanceName = serviceName.orEmpty(),
            host = hostAddress(),
            port = port,
            name = txt("name"),
        )
    }

    /**
     * The bridge listens on IPv4 only, and a scoped IPv6 address
     * (`fe80::1%wlan0`) cannot be put in a URL, so only IPv4 is taken.
     */
    private fun NsdServiceInfo.hostAddress(): String? {
        val addresses = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            hostAddresses
        } else {
            @Suppress("DEPRECATION")
            listOfNotNull(host)
        }
        return addresses.filterIsInstance<Inet4Address>().firstOrNull()?.hostAddress
    }

    private fun NsdServiceInfo.txt(key: String): String? =
        attributes?.get(key)?.toString(Charsets.UTF_8)?.takeIf { it.isNotBlank() }

    private companion object {
        const val SERVICE_TYPE = "_wowsinsight._tcp."
        const val RESOLVE_ATTEMPTS = 5
        const val RESOLVE_RETRY_DELAY_MS = 400L
    }
}
