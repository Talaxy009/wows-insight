package com.talaxy.wowsinsight.data.bridge

import android.content.Context
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.emptyPreferences
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import com.talaxy.wowsinsight.data.model.GameServer
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import java.io.IOException

val Context.arenaDataStore: DataStore<Preferences> by preferencesDataStore(name = "arena")

/**
 * The pairing key: the four digits shown on the PC, sent as the bearer token.
 *
 * The key space is tiny (10,000 keys), so the bridge rate-limits wrong keys.
 */
object PairingKey {
    const val LENGTH = 4

    /**
     * What the user typed, in the form the bridge expects: digits only, at most
     * [LENGTH], left-padded with zeros (`"482"` → `"0482"`). `null` when the
     * input is empty or too long.
     */
    fun normalize(raw: String): String? {
        val digits = raw.filter { it in '0'..'9' }
        if (digits.isEmpty() || digits.length > LENGTH) return null
        return digits.padStart(LENGTH, '0')
    }
}

/**
 * The PC this phone is paired with.
 *
 * It is kept under its own Preferences DataStore key (`arena.paired_pc`) and in
 * its own file, so it can never leak into the favorites list or into a
 * favorites archive. `hosts` may hold several addresses because a PC with
 * several network adapters advertises all of them.
 */
@Serializable
data class PairingInfo(
    val name: String? = null,
    val hosts: List<String> = emptyList(),
    val port: Int = DEFAULT_PORT,
    /** The four-digit pairing key, sent as the bearer token. */
    val token: String = "",
    /** The realm the user picked by hand; the bridge's own `realm` wins. */
    val manualRealm: String? = null,
) {
    val endpoints: List<BridgeEndpoint>
        get() = hosts.map { it.trim() }
            .filter { it.isNotEmpty() }
            .distinct()
            .map { BridgeEndpoint(it, port) }

    val manualServer: GameServer? get() = GameServer.fromApi(manualRealm)

    companion object {
        /** The port the bridge uses unless it had to fall back to a random one. */
        const val DEFAULT_PORT = 47605
    }
}

/** Reads and writes the paired PC. */
interface PairingStore {
    val pairing: Flow<PairingInfo?>

    suspend fun save(pairing: PairingInfo)
    suspend fun setManualRealm(server: GameServer?)
    suspend fun forget()
}

class DataStorePairingStore(
    private val dataStore: DataStore<Preferences>,
    private val json: Json,
) : PairingStore {

    override val pairing: Flow<PairingInfo?> =
        dataStore.data
            .catch { error ->
                if (error is IOException) emit(emptyPreferences()) else throw error
            }
            .map { preferences -> decode(preferences[STORAGE_KEY]) }

    override suspend fun save(pairing: PairingInfo) {
        dataStore.edit { preferences ->
            preferences[STORAGE_KEY] = json.encodeToString(PairingInfo.serializer(), pairing)
        }
    }

    override suspend fun setManualRealm(server: GameServer?) {
        val current = pairing.first() ?: return
        save(current.copy(manualRealm = server?.apiValue))
    }

    override suspend fun forget() {
        dataStore.edit { preferences -> preferences.remove(STORAGE_KEY) }
    }

    /** An unreadable payload must not break the arena page: it reads as "not paired". */
    private fun decode(raw: String?): PairingInfo? {
        if (raw.isNullOrBlank()) return null
        return runCatching { json.decodeFromString(PairingInfo.serializer(), raw) }.getOrNull()
    }

    private companion object {
        val STORAGE_KEY = stringPreferencesKey("arena.paired_pc")
    }
}
