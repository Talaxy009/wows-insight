package com.talaxy.wowsinsight.data.bridge

import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress

/**
 * Decides whether a bridge host may be reached over plaintext HTTP.
 *
 * Network Security Config cannot allow cleartext per address range, so the
 * manifest permits it for the whole app and this guard is the real limit: only
 * an RFC 1918 / link-local / IPv6 ULA literal and a `.local` mDNS name get an
 * `http://` URL. A public IP and an ordinary domain name are forced to HTTPS,
 * so a tampered pairing string cannot turn the app into a cleartext client for
 * a host on the internet.
 *
 * Every address here must already come from the pairing the user confirmed.
 */
object CleartextGuard {

    private const val LOCAL_SUFFIX = ".local"

    fun allowsCleartext(host: String): Boolean {
        val name = host.trim().removeSurrounding("[", "]")
        if (name.isEmpty()) return false
        if (name.length > LOCAL_SUFFIX.length && name.endsWith(LOCAL_SUFFIX, ignoreCase = true)) {
            return true
        }
        return when (val address = parseLiteral(name)) {
            is Inet4Address -> isPrivateIpv4(address.address)
            is Inet6Address -> isPrivateIpv6(address)
            else -> false
        }
    }

    /**
     * Only literals are parsed. [InetAddress.getByName] resolves names through
     * DNS, so a host that cannot be a literal is rejected without a lookup.
     */
    private fun parseLiteral(host: String): InetAddress? {
        val looksLikeLiteral = host.contains(':') || host.all { it.isDigit() || it == '.' }
        if (!looksLikeLiteral) return null
        return runCatching { InetAddress.getByName(host) }.getOrNull()
    }

    private fun isPrivateIpv4(bytes: ByteArray): Boolean {
        if (bytes.size != 4) return false
        val first = bytes[0].toInt() and 0xFF
        val second = bytes[1].toInt() and 0xFF
        return when {
            first == 10 -> true // 10.0.0.0/8
            first == 172 && second in 16..31 -> true // 172.16.0.0/12
            first == 192 && second == 168 -> true // 192.168.0.0/16
            first == 169 && second == 254 -> true // 169.254.0.0/16 link-local
            else -> false
        }
    }

    private fun isPrivateIpv6(address: Inet6Address): Boolean {
        // Loopback is deliberately not allowed: the bridge listens on the PC,
        // never on the phone itself.
        if (address.isLoopbackAddress) return false
        val bytes = address.address
        val first = bytes[0].toInt() and 0xFF
        val second = bytes[1].toInt() and 0xFF
        return when {
            (first and 0xFE) == 0xFC -> true // fc00::/7 unique local
            first == 0xFE && (second and 0xC0) == 0x80 -> true // fe80::/10 link-local
            else -> false
        }
    }
}
