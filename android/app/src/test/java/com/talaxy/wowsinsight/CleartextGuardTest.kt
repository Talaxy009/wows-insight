package com.talaxy.wowsinsight

import com.talaxy.wowsinsight.data.bridge.CleartextGuard
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The manifest permits cleartext for the whole app, so this guard is the only
 * thing keeping `http://` away from hosts outside the local network.
 */
class CleartextGuardTest {

    @Test
    fun privateIpv4RangesAreAllowed() {
        assertTrue(CleartextGuard.allowsCleartext("192.168.1.5"))
        assertTrue(CleartextGuard.allowsCleartext("10.0.0.8"))
        assertTrue(CleartextGuard.allowsCleartext("172.16.0.1"))
        assertTrue(CleartextGuard.allowsCleartext("172.31.255.254"))
        assertTrue(CleartextGuard.allowsCleartext("169.254.10.1"))
        assertTrue(CleartextGuard.allowsCleartext(" 192.168.0.2 "))
    }

    @Test
    fun privateIpv6RangesAreAllowed() {
        assertTrue(CleartextGuard.allowsCleartext("fd00::1"))
        assertTrue(CleartextGuard.allowsCleartext("fc00::1"))
        assertTrue(CleartextGuard.allowsCleartext("fe80::1"))
        assertTrue(CleartextGuard.allowsCleartext("[fd12:3456::1]"))
    }

    @Test
    fun localHostNamesAreAllowed() {
        assertTrue(CleartextGuard.allowsCleartext("desktop.local"))
        assertTrue(CleartextGuard.allowsCleartext("My-PC.Local"))
    }

    @Test
    fun publicAddressesAreRejected() {
        assertFalse(CleartextGuard.allowsCleartext("8.8.8.8"))
        assertFalse(CleartextGuard.allowsCleartext("1.1.1.1"))
        assertFalse(CleartextGuard.allowsCleartext("172.32.0.1"))
        assertFalse(CleartextGuard.allowsCleartext("172.15.255.255"))
        assertFalse(CleartextGuard.allowsCleartext("192.169.1.1"))
        assertFalse(CleartextGuard.allowsCleartext("11.0.0.1"))
        assertFalse(CleartextGuard.allowsCleartext("2001:4860:4860::8888"))
    }

    @Test
    fun ordinaryDomainNamesAreRejected() {
        assertFalse(CleartextGuard.allowsCleartext("example.com"))
        assertFalse(CleartextGuard.allowsCleartext("bridge.example.com"))
        assertFalse(CleartextGuard.allowsCleartext("192.168.1.5.example.com"))
        assertFalse(CleartextGuard.allowsCleartext("local"))
        assertFalse(CleartextGuard.allowsCleartext(".local"))
        assertFalse(CleartextGuard.allowsCleartext(""))
        assertFalse(CleartextGuard.allowsCleartext("   "))
    }

    @Test
    fun loopbackIsNotTreatedAsALanAddress() {
        assertFalse(CleartextGuard.allowsCleartext("127.0.0.1"))
        assertFalse(CleartextGuard.allowsCleartext("::1"))
    }
}
