package com.talaxy.wowsinsight.ui.navigation

import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Groups
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.outlined.Groups
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.ViewModelStoreOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.LocalViewModelStoreOwner
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NavDestination
import androidx.navigation.NavDestination.Companion.hasRoute
import androidx.navigation.NavGraph.Companion.findStartDestination
import androidx.navigation.NavHostController
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import androidx.navigation.toRoute
import com.talaxy.wowsinsight.AppContainer
import com.talaxy.wowsinsight.R
import com.talaxy.wowsinsight.data.model.BattleMode
import com.talaxy.wowsinsight.data.model.GameServer
import com.talaxy.wowsinsight.data.model.PlayerSummary
import com.talaxy.wowsinsight.ui.about.AboutScreen
import com.talaxy.wowsinsight.ui.arena.ArenaScreen
import com.talaxy.wowsinsight.ui.arena.ArenaViewModel
import com.talaxy.wowsinsight.ui.arena.PairingSheet
import com.talaxy.wowsinsight.ui.favorites.FavoritesViewModel
import com.talaxy.wowsinsight.ui.player.PlayerScreen
import com.talaxy.wowsinsight.ui.player.PlayerViewModel
import com.talaxy.wowsinsight.ui.search.SearchScreen
import com.talaxy.wowsinsight.ui.search.SearchViewModel
import com.talaxy.wowsinsight.ui.ship.ShipDetailScreen

private const val PLAYER_VIEW_MODEL_KEY = "player"

/** The two top-level destinations of the bottom bar. */
private enum class TopLevelDestination(
    val route: Any,
    val selectedIcon: ImageVector,
    val unselectedIcon: ImageVector,
    val labelRes: Int,
) {
    SEARCH(SearchRoute, Icons.Filled.Search, Icons.Outlined.Search, R.string.tab_search),
    ARENA(ArenaRoute, Icons.Filled.Groups, Icons.Outlined.Groups, R.string.tab_arena),
}

@Composable
fun WoWsInsightApp(container: AppContainer) {
    val navController = rememberNavController()
    val favoritesViewModel: FavoritesViewModel = viewModel(
        factory = FavoritesViewModel.factory(
            repository = container.favoritesRepository,
            fileService = container.favoritesFileService,
        ),
    )
    val favorites by favoritesViewModel.favorites.collectAsStateWithLifecycle()

    val backStackEntry by navController.currentBackStackEntryAsState()
    val destination = backStackEntry?.destination
    val topLevel = TopLevelDestination.entries.firstOrNull { destination.hasRouteOf(it) }

    Scaffold(
        // Each screen keeps its own Scaffold, so this one only contributes the
        // bottom bar; the window insets stay with the inner screens.
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        bottomBar = {
            if (topLevel != null) {
                NavigationBar {
                    TopLevelDestination.entries.forEach { item ->
                        val selected = item == topLevel
                        NavigationBarItem(
                            selected = selected,
                            onClick = { navController.switchTab(item) },
                            icon = {
                                Icon(
                                    imageVector = if (selected) {
                                        item.selectedIcon
                                    } else {
                                        item.unselectedIcon
                                    },
                                    contentDescription = null,
                                )
                            },
                            label = { Text(stringResource(item.labelRes)) },
                        )
                    }
                }
            }
        },
    ) { innerPadding ->
        NavHost(
            navController = navController,
            startDestination = SearchRoute,
            // Consuming the bar's padding keeps the inner Scaffolds from adding
            // the navigation bar inset a second time.
            modifier = Modifier
                .padding(innerPadding)
                .consumeWindowInsets(innerPadding),
        ) {
            composable<SearchRoute> {
                val searchViewModel: SearchViewModel = viewModel(
                    factory = SearchViewModel.factory(container.playerRepository),
                )
                val uiState by searchViewModel.uiState.collectAsStateWithLifecycle()

                SearchScreen(
                    uiState = uiState,
                    favorites = favorites,
                    messages = favoritesViewModel.messages,
                    onQueryChange = searchViewModel::onQueryChange,
                    onServerChange = searchViewModel::onServerChange,
                    onSearchNow = searchViewModel::searchNow,
                    onClearQuery = searchViewModel::clearQuery,
                    onOpenPlayer = { player, server ->
                        navController.navigate(
                            PlayerRoute(
                                accountId = player.accountId,
                                nickname = player.nickname,
                                server = server.apiValue,
                            ),
                        )
                    },
                    onToggleFavorite = favoritesViewModel::toggle,
                    onRemoveFavorite = favoritesViewModel::remove,
                    onMoveFavorite = favoritesViewModel::move,
                    onMoveFavoriteBy = favoritesViewModel::moveBy,
                    onImport = favoritesViewModel::import,
                    onExport = favoritesViewModel::export,
                    onOpenAbout = { navController.navigate(AboutRoute) },
                )
            }

            composable<ArenaRoute> {
                val arenaViewModel: ArenaViewModel = viewModel(
                    factory = ArenaViewModel.factory(
                        repository = container.arenaRepository,
                        pairingStore = container.pairingStore,
                        discovery = container.bridgeDiscovery,
                    ),
                )
                val uiState by arenaViewModel.uiState.collectAsStateWithLifecycle()
                var showPairing by remember { mutableStateOf(false) }
                val server = uiState.server

                // A successful pairing stores the PC; the sheet has done its job.
                LaunchedEffect(uiState.pairing) {
                    if (uiState.pairing != null) showPairing = false
                }
                ArenaScreen(
                    uiState = uiState,
                    onOpenPairing = { showPairing = true },
                    onReconnect = arenaViewModel::reconnect,
                    onForget = arenaViewModel::forget,
                    onSelectServer = arenaViewModel::selectServer,
                    onOpenPlayer = { row ->
                        // Without a realm the player page would show the wrong
                        // account, and a row has no account to open until its
                        // nickname has been resolved (a bot never is).
                        val accountId = row.accountId
                        if (server != null && accountId != null) {
                            navController.navigate(
                                PlayerRoute(
                                    accountId = accountId,
                                    nickname = row.nickname ?: accountId.toString(),
                                    server = server.apiValue,
                                ),
                            )
                        }
                    },
                    onForegroundSession = arenaViewModel::foregroundSession,
                )

                if (showPairing) {
                    PairingSheet(
                        uiState = uiState,
                        onDismiss = {
                            showPairing = false
                            arenaViewModel.dismissPairingError()
                        },
                        onStartDiscovery = arenaViewModel::startDiscovery,
                        onStopDiscovery = arenaViewModel::stopDiscovery,
                        onSubmit = { host, port, token ->
                            arenaViewModel.pair(host, port, token)
                        },
                    )
                }
            }

            composable<AboutRoute> {
                AboutScreen(onBack = { navController.popBackStack() })
            }

            composable<PlayerRoute> { entry ->
                val playerViewModel = playerViewModel(
                    route = entry.toRoute<PlayerRoute>(),
                    container = container,
                )
                val uiState by playerViewModel.uiState.collectAsStateWithLifecycle()

                PlayerScreen(
                    uiState = uiState,
                    favorites = favorites,
                    onBack = { navController.popBackStack() },
                    onLoadIfNeeded = playerViewModel::loadIfNeeded,
                    onRetry = playerViewModel::refresh,
                    onRefresh = playerViewModel::refresh,
                    onDismissError = playerViewModel::dismissError,
                    onToggleFavorite = favoritesViewModel::toggle,
                    onModeSelected = playerViewModel::selectMode,
                    onSortSelected = playerViewModel::setSort,
                    onChartMetricSelected = playerViewModel::setChartMetric,
                    onChartBreakdownSelected = playerViewModel::setChartBreakdown,
                    onShipClick = { ship, mode ->
                        navController.navigate(
                            ShipRoute(shipId = ship.ship.shipId, mode = mode.apiCode),
                        )
                    },
                )
            }

            composable<ShipRoute> { entry ->
                val route = entry.toRoute<ShipRoute>()
                val parentEntry = remember(entry) {
                    navController.getBackStackEntry<PlayerRoute>()
                }
                val playerViewModel = playerViewModel(
                    route = parentEntry.toRoute<PlayerRoute>(),
                    container = container,
                    owner = parentEntry,
                )
                val uiState by playerViewModel.uiState.collectAsStateWithLifecycle()
                val mode = BattleMode.fromApi(route.mode) ?: BattleMode.PVP
                val ship = uiState.report?.ships?.firstOrNull {
                    it.ship.shipId == route.shipId
                }

                LaunchedEffect(Unit) {
                    playerViewModel.loadIfNeeded()
                }

                ShipDetailScreen(
                    ship = ship,
                    mode = mode,
                    isLoading = uiState.isLoading,
                    error = uiState.error,
                    onBack = { navController.popBackStack() },
                    onRetry = playerViewModel::refresh,
                )
            }
        }
    }
}

/** True when [destination] is the route of [item]. */
private fun NavDestination?.hasRouteOf(item: TopLevelDestination): Boolean = when (item) {
    TopLevelDestination.SEARCH -> this?.hasRoute<SearchRoute>() == true
    TopLevelDestination.ARENA -> this?.hasRoute<ArenaRoute>() == true
}

/**
 * Switches tabs without stacking duplicates, and keeps each tab's own back
 * stack and scroll position.
 */
private fun NavHostController.switchTab(item: TopLevelDestination) {
    navigate(item.route) {
        popUpTo(graph.findStartDestination().id) { saveState = true }
        launchSingleTop = true
        restoreState = true
    }
}

/**
 * The player page and the ship page share one [PlayerViewModel], owned by the
 * player's back stack entry, so opening a ship does not reload the report.
 */
@Composable
private fun playerViewModel(
    route: PlayerRoute,
    container: AppContainer,
    owner: ViewModelStoreOwner = checkNotNull(LocalViewModelStoreOwner.current),
): PlayerViewModel = viewModel(
    viewModelStoreOwner = owner,
    key = PLAYER_VIEW_MODEL_KEY,
    factory = PlayerViewModel.factory(
        account = PlayerSummary(route.accountId, route.nickname),
        server = GameServer.fromApi(route.server) ?: GameServer.ASIA,
        repository = container.playerRepository,
        favoritesRepository = container.favoritesRepository,
    ),
)
