package com.talaxy.wowsinsight.ui.navigation

import kotlinx.serialization.Serializable

@Serializable
data object SearchRoute

/** The second top-level destination: the live battle roster. */
@Serializable
data object ArenaRoute

@Serializable
data class PlayerRoute(
    val accountId: Long,
    val nickname: String,
    val server: String,
)

@Serializable
data class ShipRoute(
    val shipId: Long,
    val mode: String,
)

@Serializable
data object AboutRoute
