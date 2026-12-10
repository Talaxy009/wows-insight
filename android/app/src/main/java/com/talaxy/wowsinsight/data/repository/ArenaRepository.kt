package com.talaxy.wowsinsight.data.repository

import com.talaxy.wowsinsight.data.bridge.ArenaPoll
import com.talaxy.wowsinsight.data.bridge.BridgeApi
import com.talaxy.wowsinsight.data.bridge.BridgeEndpoint
import com.talaxy.wowsinsight.data.bridge.BridgeException
import com.talaxy.wowsinsight.data.bridge.BridgeHello
import com.talaxy.wowsinsight.data.bridge.BridgeProtocol
import com.talaxy.wowsinsight.data.bridge.PairingInfo
import com.talaxy.wowsinsight.data.model.BattleMode
import com.talaxy.wowsinsight.data.model.GameServer
import com.talaxy.wowsinsight.data.model.ModeStats
import com.talaxy.wowsinsight.data.model.ShipInfo
import com.talaxy.wowsinsight.data.model.ShipNameLanguage
import com.talaxy.wowsinsight.data.remote.ApiException
import com.talaxy.wowsinsight.data.remote.YuyukoApi
import com.talaxy.wowsinsight.data.remote.toModeStats
import com.talaxy.wowsinsight.data.remote.toShipInfo
import com.talaxy.wowsinsight.util.runCatchingCancellable

/** What one layer-1 request contributes to a roster row. */
data class ArenaShipStats(
    val nickname: String?,
    /** The clan's abbreviation, "[TAG]"; the roster shows no full name. */
    val clanTag: String?,
    val ship: ShipInfo?,
    /** `null` when the account has no record of this ship in the battle type. */
    val stats: ModeStats?,
    val isHidden: Boolean = false,
)

/** What one layer-2 request contributes to a roster row. */
data class ArenaPlayerStats(
    val stats: ModeStats?,
    val isHidden: Boolean = false,
)

/** Envelope codes the service answers with for an account that hides its records. */
private val ApiException.Api.hidesRecords: Boolean
    get() = code == 401 || code == 403 || code == 541

/** Everything the arena page needs from the bridge and the Yuyuko service. */
interface ArenaRepository {
    /** Checks the app / protocol version and the pairing key of a pairing. */
    suspend fun handshake(pairing: PairingInfo): BridgeHello

    /** One long-poll request; `rev` is the last snapshot already applied. */
    suspend fun pollArena(pairing: PairingInfo, rev: Int?): ArenaPoll

    /** The account behind an in-battle nickname; `null` when it does not exist. */
    suspend fun resolveAccount(nickname: String, server: GameServer): Long?

    suspend fun shipStats(
        accountId: Long,
        shipId: Long,
        server: GameServer,
        mode: BattleMode,
    ): ArenaShipStats

    suspend fun playerStats(
        accountId: Long,
        server: GameServer,
        mode: BattleMode,
    ): ArenaPlayerStats

    /** The encyclopedia fallback used when the account never played the ship. */
    suspend fun shipInfo(shipId: Long, server: GameServer): ShipInfo?
}

/**
 * Combines the bridge with the two Yuyuko layers.
 *
 * Every failure is the caller's to render: the arena page must keep showing the
 * roster even when the service is down, so nothing here returns a partial
 * "success".
 */
class DefaultArenaRepository(
    private val bridgeApi: BridgeApi,
    private val api: YuyukoApi,
) : ArenaRepository {

    override suspend fun handshake(pairing: PairingInfo): BridgeHello = withEndpoints(pairing) { endpoint ->
        val hello = bridgeApi.hello(endpoint)
        if (!BridgeProtocol.isCompatible(hello)) throw BridgeException.Incompatible
        // Only /v1/arena checks the key, so one short poll validates it.
        bridgeApi.arena(endpoint, pairing.token, rev = null, waitSeconds = TOKEN_CHECK_WAIT_SECONDS)
        hello
    }

    override suspend fun pollArena(pairing: PairingInfo, rev: Int?): ArenaPoll =
        withEndpoints(pairing) { endpoint ->
            bridgeApi.arena(endpoint, pairing.token, rev, POLL_WAIT_SECONDS)
        }

    override suspend fun shipStats(
        accountId: Long,
        shipId: Long,
        server: GameServer,
        mode: BattleMode,
    ): ArenaShipStats {
        val data = try {
            api.shipInfo(accountId, shipId, server)
        } catch (error: ApiException.Api) {
            if (!error.hidesRecords) throw error
            return ArenaShipStats(nickname = null, clanTag = null, ship = null, stats = null, isHidden = true)
        } ?: return ArenaShipStats(nickname = null, clanTag = null, ship = null, stats = null)
        val user = data.userInfo
        val typeInfo = data.typeInfo?.get(mode.apiCode)
        return ArenaShipStats(
            nickname = user?.userName?.takeIf { it.isNotBlank() },
            clanTag = user?.clanInfo?.displayTag,
            ship = data.shipInfo?.takeIf { it.hasName }?.toShipInfo(ShipNameLanguage.current(), server, shipId),
            // `battle == false` means the type was never played; an absent flag
            // is unknown and does not hide the stats.
            stats = typeInfo?.takeIf { it.battle != false }?.toModeStats(),
            isHidden = user != null && user.userName.isNullOrBlank(),
        )
    }

    override suspend fun playerStats(
        accountId: Long,
        server: GameServer,
        mode: BattleMode,
    ): ArenaPlayerStats = try {
        ArenaPlayerStats(stats = api.accountOverview(accountId, server).modes[mode])
    } catch (_: ApiException.NotFound) {
        // `info2` answers without a user name for an account without public
        // records; that is "hidden", not "failed".
        ArenaPlayerStats(stats = null, isHidden = true)
    } catch (error: ApiException.Api) {
        if (!error.hidesRecords) throw error
        ArenaPlayerStats(stats = null, isHidden = true)
    }

    override suspend fun shipInfo(shipId: Long, server: GameServer): ShipInfo? =
        api.encyclopediaShip(shipId)?.toShipInfo(ShipNameLanguage.current(), server, shipId)

    override suspend fun resolveAccount(nickname: String, server: GameServer): Long? =
        api.arenaAccount(nickname, server)

    /** Tries every advertised address in order and reports the last failure. */
    private suspend fun <T> withEndpoints(
        pairing: PairingInfo,
        block: suspend (BridgeEndpoint) -> T,
    ): T {
        var last: Throwable = BridgeException.Network
        for (endpoint in pairing.endpoints) {
            val result = runCatchingCancellable { block(endpoint) }
            result.getOrNull()?.let { return it }
            val failure = result.exceptionOrNull() ?: continue
            // A bridge that answered is a definitive "no": the next address of
            // the same PC would answer the same, and every wrong key spends the
            // bridge's failure budget for this phone's address.
            if (failure is BridgeException.Unauthorized ||
                failure is BridgeException.Incompatible ||
                failure is BridgeException.RateLimited
            ) {
                throw failure
            }
            last = failure
        }
        throw last
    }

    private companion object {
        const val POLL_WAIT_SECONDS = 25
        const val TOKEN_CHECK_WAIT_SECONDS = 1
    }
}
