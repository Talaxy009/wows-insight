package com.talaxy.wowsinsight.data.bridge

import com.talaxy.wowsinsight.util.arrayOrNull
import com.talaxy.wowsinsight.util.intOrNull
import com.talaxy.wowsinsight.util.longOrNull
import com.talaxy.wowsinsight.util.objectOrNull
import com.talaxy.wowsinsight.util.stringOrNull
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement

/** `GET /v1/hello`; every field is optional so an unknown bridge still answers. */
@Serializable
data class BridgeHelloDto(
    val app: String? = null,
    val protocol: Int? = null,
    val name: String? = null,
)

/**
 * One `GET /v1/arena` snapshot.
 *
 * [arena] is kept as raw JSON: it is the game file forwarded verbatim, and one
 * unreadable row must never drop the whole roster, so it is decoded leniently
 * by [toArenaInfoDto] instead of by the serializer.
 */
@Serializable
data class ArenaSnapshotDto(
    val protocol: Int? = null,
    val rev: Int? = null,
    val gameRunning: Boolean? = null,
    val realm: String? = null,
    val arenaModifiedAt: String? = null,
    val arena: JsonElement? = null,
)

/** `tempArenaInfo.json`; every field may be missing or `null`. */
data class ArenaInfoDto(
    val matchGroup: String? = null,
    val mapDisplayName: String? = null,
    val mapName: String? = null,
    val dateTime: String? = null,
    val playerName: String? = null,
    val vehicles: List<ArenaVehicleDto> = emptyList(),
)

/** One `vehicles[]` row; [id] is an in-battle entity id, not an account id. */
data class ArenaVehicleDto(
    val id: Long? = null,
    val name: String? = null,
    val shipId: Long? = null,
    val relation: Int? = null,
)

/** `null` when the payload is not an object at all, e.g. a string or `null`. */
internal fun JsonElement?.toArenaInfoDto(): ArenaInfoDto? {
    val obj = objectOrNull() ?: return null
    return ArenaInfoDto(
        matchGroup = obj.stringOrNull("matchGroup"),
        mapDisplayName = obj.stringOrNull("mapDisplayName"),
        mapName = obj.stringOrNull("mapName"),
        dateTime = obj.stringOrNull("dateTime"),
        playerName = obj.stringOrNull("playerName"),
        vehicles = obj.arrayOrNull("vehicles")?.mapNotNull { it.toArenaVehicleDto() }.orEmpty(),
    )
}

/** `null` for a row that is not an object; the rest of the roster survives. */
internal fun JsonElement?.toArenaVehicleDto(): ArenaVehicleDto? {
    val obj = objectOrNull() ?: return null
    return ArenaVehicleDto(
        id = obj.longOrNull("id"),
        name = obj.stringOrNull("name"),
        shipId = obj.longOrNull("shipId"),
        relation = obj.intOrNull("relation"),
    )
}
