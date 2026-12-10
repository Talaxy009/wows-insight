package com.talaxy.wowsinsight.util

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull

/**
 * Tolerant readers for the game file (`tempArenaInfo.json`).
 *
 * The bridge forwards it verbatim and the game may change its shape, so it is
 * read field by field instead of by the serializer: a missing key, a `null` and
 * a wrong type all become `null`, and one odd row never drops the whole roster.
 */

internal fun JsonElement?.objectOrNull(): JsonObject? = this as? JsonObject

internal fun JsonObject.arrayOrNull(key: String): JsonArray? = this[key] as? JsonArray

/** A non-blank JSON string; numbers, booleans and `null` become `null`. */
internal fun JsonObject.stringOrNull(key: String): String? =
    (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotBlank() }

/** A 64-bit integer, also accepting a numeric string or an integral double. */
internal fun JsonObject.longOrNull(key: String): Long? {
    val primitive = this[key] as? JsonPrimitive ?: return null
    return primitive.longOrNull
        ?: primitive.doubleOrNull?.takeIf { it.isFinite() }?.toLong()
        ?: primitive.content.trim().toLongOrNull()
}

/** A 32-bit integer; wider values are clamped instead of throwing. */
internal fun JsonObject.intOrNull(key: String): Int? =
    longOrNull(key)?.coerceIn(Int.MIN_VALUE.toLong(), Int.MAX_VALUE.toLong())?.toInt()
