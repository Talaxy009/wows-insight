package com.talaxy.wowsinsight

import androidx.datastore.preferences.core.PreferenceDataStoreFactory
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import com.talaxy.wowsinsight.data.bridge.DataStorePairingStore
import com.talaxy.wowsinsight.data.bridge.PairingInfo
import com.talaxy.wowsinsight.data.bridge.PairingKey
import com.talaxy.wowsinsight.data.favorites.DataStoreFavoritesRepository
import com.talaxy.wowsinsight.data.model.FavoritePlayer
import com.talaxy.wowsinsight.data.model.GameServer
import com.talaxy.wowsinsight.data.model.PlayerSummary
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class PairingStoreTest {
    @get:Rule
    val folder = TemporaryFolder()

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val json = Json {
        ignoreUnknownKeys = true
        coerceInputValues = true
        explicitNulls = false
        encodeDefaults = true
    }
    private lateinit var pairingStore: DataStorePairingStore
    private lateinit var favoritesRepository: DataStoreFavoritesRepository

    private val pairing = PairingInfo(
        name = "DESKTOP",
        hosts = listOf("192.168.1.5", "10.0.0.8"),
        port = 47605,
        token = "0482",
    )

    @Before
    fun setUp() {
        // Both stores share one DataStore here on purpose: the pairing must not
        // disturb the `favorites.players` key the archive is built from.
        val dataStore = PreferenceDataStoreFactory.create(scope = scope) {
            File(folder.root, "shared.preferences_pb")
        }
        pairingStore = DataStorePairingStore(dataStore, json)
        favoritesRepository = DataStoreFavoritesRepository(dataStore, json)
    }

    @After
    fun tearDown() {
        scope.cancel()
    }

    @Test
    fun aPairingRoundTrips() = runBlocking {
        pairingStore.save(pairing)

        val stored = requireNotNull(pairingStore.pairing.first())
        assertEquals("DESKTOP", stored.name)
        assertEquals(listOf("192.168.1.5", "10.0.0.8"), stored.hosts)
        assertEquals(47605, stored.port)
        assertEquals("0482", stored.token)
        assertEquals(
            listOf("192.168.1.5", "10.0.0.8"),
            stored.endpoints.map { it.host },
        )
        assertEquals(47605, stored.endpoints.first().port)
    }

    @Test
    fun savingAPairingLeavesTheFavoritesUntouched() = runBlocking {
        val favorite = FavoritePlayer(3_002_439_652, "Yamato", GameServer.ASIA)
        favoritesRepository.importArchive(listOf(favorite))

        pairingStore.save(pairing)
        pairingStore.setManualRealm(GameServer.EU)

        assertEquals(listOf(favorite), favoritesRepository.snapshot())
    }

    @Test
    fun savingFavoritesLeavesThePairingUntouched() = runBlocking {
        pairingStore.save(pairing)

        favoritesRepository.toggle(PlayerSummary(3_002_439_652, "Yamato"), GameServer.ASIA)

        assertEquals(pairing, pairingStore.pairing.first())
    }

    @Test
    fun theManualRealmIsStoredWithThePairing() = runBlocking {
        pairingStore.save(pairing)

        pairingStore.setManualRealm(GameServer.CN)

        val stored = requireNotNull(pairingStore.pairing.first())
        assertEquals(GameServer.CN, stored.manualServer)
        assertEquals("0482", stored.token)
    }

    @Test
    fun forgettingRemovesThePairing() = runBlocking {
        pairingStore.save(pairing)
        pairingStore.forget()

        assertNull(pairingStore.pairing.first())
    }

    @Test
    fun theKeyIsPaddedToFourDigits() {
        assertEquals("0482", PairingKey.normalize("482"))
        assertEquals("0482", PairingKey.normalize("0482"))
        assertEquals("0000", PairingKey.normalize("0"))
        assertEquals("1234", PairingKey.normalize(" 12 34 "))
        assertNull(PairingKey.normalize(""))
        assertNull(PairingKey.normalize("12345"))
    }

    @Test
    fun aCorruptValueIsIgnored() = runBlocking {
        val dataStore = PreferenceDataStoreFactory.create(scope = scope) {
            File(folder.root, "shared.preferences_pb")
        }
        dataStore.edit { preferences ->
            preferences[stringPreferencesKey("arena.paired_pc")] = "not json"
        }

        // An unreadable payload must not break the arena page.
        assertNull(DataStorePairingStore(dataStore, json).pairing.first())
    }
}
