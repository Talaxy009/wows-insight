package com.talaxy.wowsinsight.ui.arena

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.outlined.Computer
import androidx.compose.material.icons.outlined.HourglassEmpty
import androidx.compose.material.icons.outlined.LinkOff
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.talaxy.wowsinsight.R
import com.talaxy.wowsinsight.data.model.ArenaModes
import com.talaxy.wowsinsight.data.model.ArenaRoster
import com.talaxy.wowsinsight.data.model.ArenaSide
import com.talaxy.wowsinsight.data.model.GameServer
import com.talaxy.wowsinsight.data.model.PlayerRating
import com.talaxy.wowsinsight.ui.components.EmptyState
import com.talaxy.wowsinsight.ui.components.EndAlignedDropdownMenu
import com.talaxy.wowsinsight.ui.components.ListHeader
import com.talaxy.wowsinsight.ui.components.LoadingState
import com.talaxy.wowsinsight.ui.components.SelectedMenuItem
import com.talaxy.wowsinsight.ui.components.SectionCard
import com.talaxy.wowsinsight.ui.theme.ratingColor
import com.talaxy.wowsinsight.ui.util.StatFormat
import com.talaxy.wowsinsight.ui.util.labelRes
import com.talaxy.wowsinsight.ui.util.typeLabelRes

private const val RELEASES_URL = "https://github.com/Talaxy009/wows-insight/releases"

/**
 * The battle page: connection state, roster summary and the two team lists.
 *
 * Polling only runs while the page is started, and the screen is kept on for
 * as long as the page is composed.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ArenaScreen(
    uiState: ArenaUiState,
    onOpenPairing: () -> Unit,
    onReconnect: () -> Unit,
    onForget: () -> Unit,
    onSelectServer: (GameServer) -> Unit,
    onOpenPlayer: (ArenaRow) -> Unit,
    onForegroundSession: suspend () -> Unit,
) {
    KeepScreenOn()
    ForegroundPolling(onForegroundSession)

    val roster = uiState.roster

    Scaffold(
        containerColor = MaterialTheme.colorScheme.background,
        topBar = {
            ArenaTopBar(
                uiState = uiState,
                onReconnect = onReconnect,
                onForget = onForget,
                onSelectServer = onSelectServer,
            )
        },
    ) { innerPadding ->
        Box(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding),
        ) {
            when {
                uiState.pairing == null -> UnpairedState(onOpenPairing = onOpenPairing)

                roster == null -> when (uiState.connection) {
                    ArenaConnection.CONNECTING -> LoadingState(
                        title = stringResource(R.string.arena_state_connecting),
                    )

                    ArenaConnection.DISCONNECTED -> DisconnectedState(onRetry = onReconnect)

                    else -> WaitingState()
                }

                else -> RosterContent(
                    roster = roster,
                    uiState = uiState,
                    onOpenPlayer = onOpenPlayer,
                )
            }
        }
    }
}

/**
 * Polls only while the page is at least started.
 *
 * `repeatOnLifecycle` cancels the block when the app goes to the background and
 * restarts it on the way back, which is exactly the polling window the page
 * wants; a cancelled request never reaches the UI as an error.
 */
@Composable
private fun ForegroundPolling(onForegroundSession: suspend () -> Unit) {
    val lifecycleOwner = LocalLifecycleOwner.current
    val session by rememberUpdatedState(onForegroundSession)
    LaunchedEffect(lifecycleOwner) {
        lifecycleOwner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            session()
        }
    }
}

/**
 * `FLAG_KEEP_SCREEN_ON` for as long as the page is composed.
 *
 * `View.keepScreenOn` is the Compose-friendly spelling of the window flag and
 * is restored by `onDispose`, so leaving the page gives the screen back.
 */
@Composable
private fun KeepScreenOn() {
    val view = LocalView.current
    DisposableEffect(view) {
        view.keepScreenOn = true
        onDispose { view.keepScreenOn = false }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ArenaTopBar(
    uiState: ArenaUiState,
    onReconnect: () -> Unit,
    onForget: () -> Unit,
    onSelectServer: (GameServer) -> Unit,
) {
    var expanded by remember { mutableStateOf(false) }
    var showServers by remember { mutableStateOf(false) }

    TopAppBar(
        title = {
            Text(
                text = stringResource(R.string.tab_arena),
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
            )
        },
        actions = {
            ConnectionIndicator(connection = uiState.connection)
            Box {
                IconButton(onClick = { expanded = true }) {
                    Icon(
                        imageVector = Icons.Filled.MoreVert,
                        contentDescription = stringResource(R.string.common_more),
                    )
                }
                EndAlignedDropdownMenu(
                    expanded = expanded,
                    onDismissRequest = { expanded = false },
                ) {
                    SelectedMenuItem(
                        text = stringResource(R.string.arena_menu_reconnect),
                        selected = false,
                        onClick = {
                            expanded = false
                            onReconnect()
                        },
                    )
                    if (uiState.needsServerChoice) {
                        SelectedMenuItem(
                            text = stringResource(R.string.arena_menu_server),
                            selected = showServers,
                            onClick = { showServers = !showServers },
                        )
                        if (showServers) {
                            Text(
                                text = stringResource(R.string.arena_server_prompt),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                            )
                            GameServer.entries.forEach { option ->
                                SelectedMenuItem(
                                    text = stringResource(option.labelRes()),
                                    selected = option == uiState.server,
                                    onClick = {
                                        expanded = false
                                        onSelectServer(option)
                                    },
                                )
                            }
                        }
                    }
                    SelectedMenuItem(
                        text = stringResource(R.string.arena_menu_forget),
                        selected = false,
                        onClick = {
                            expanded = false
                            onForget()
                        },
                    )
                }
            }
        },
        colors = TopAppBarDefaults.topAppBarColors(
            containerColor = MaterialTheme.colorScheme.surface,
        ),
    )
}

@Composable
private fun ConnectionIndicator(connection: ArenaConnection) {
    val (label, color) = when (connection) {
        ArenaConnection.UNPAIRED -> stringResource(R.string.arena_state_disconnected) to
            MaterialTheme.colorScheme.outline

        ArenaConnection.CONNECTING -> stringResource(R.string.arena_state_connecting) to
            MaterialTheme.colorScheme.tertiary

        ArenaConnection.CONNECTED -> stringResource(R.string.arena_state_connected) to
            MaterialTheme.colorScheme.primary

        ArenaConnection.DISCONNECTED -> stringResource(R.string.arena_state_disconnected) to
            MaterialTheme.colorScheme.error
    }
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        modifier = Modifier.padding(end = 4.dp),
    ) {
        Surface(shape = CircleShape, color = color, modifier = Modifier.size(8.dp)) {}
        Text(
            text = label,
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
        )
    }
}

@Composable
private fun UnpairedState(onOpenPairing: () -> Unit) {
    val uriHandler = LocalUriHandler.current
    EmptyState(
        icon = Icons.Outlined.Computer,
        title = stringResource(R.string.arena_unpaired_title),
        message = stringResource(R.string.arena_unpaired_message),
        action = {
            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                FilledTonalButton(onClick = onOpenPairing) {
                    Text(stringResource(R.string.arena_connect))
                }
                TextButton(
                    onClick = {
                        // A device without a browser must not crash the app.
                        runCatching { uriHandler.openUri(RELEASES_URL) }
                    },
                ) {
                    Text(stringResource(R.string.arena_unpaired_download))
                }
            }
        },
    )
}

@Composable
private fun WaitingState() {
    EmptyState(
        icon = Icons.Outlined.HourglassEmpty,
        title = stringResource(R.string.arena_state_waiting),
        message = stringResource(R.string.arena_state_waiting_message),
    )
}

@Composable
private fun DisconnectedState(onRetry: () -> Unit) {
    EmptyState(
        icon = Icons.Outlined.LinkOff,
        title = stringResource(R.string.arena_state_disconnected),
        message = stringResource(R.string.arena_state_disconnected_message),
        action = {
            FilledTonalButton(onClick = onRetry) {
                Text(stringResource(R.string.common_retry))
            }
        },
    )
}

@Composable
private fun RosterContent(
    roster: ArenaRoster,
    uiState: ArenaUiState,
    onOpenPlayer: (ArenaRow) -> Unit,
) {
    val allies = remember(uiState.rows) { uiState.rows.filter { it.side == ArenaSide.ALLIES } }
    val enemies = remember(uiState.rows) { uiState.rows.filter { it.side == ArenaSide.ENEMIES } }
    // Co-op is fought against bots, so the enemy section is not shown at all.
    val hideEnemies = ArenaModes.hidesEnemyTeam(uiState.mode)

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 16.dp, top = 8.dp, end = 16.dp, bottom = 16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item(key = "summary") {
            SummaryCard(roster = roster, uiState = uiState)
        }

        item(key = "allies-header") {
            ListHeader(
                title = stringResource(R.string.arena_section_allies),
                count = allies.size,
            )
        }
        items(allies, key = { it.id }) { row ->
            ArenaRowCard(row = row, onClick = { onOpenPlayer(row) })
        }

        if (!hideEnemies) {
            item(key = "enemies-header") {
                ListHeader(
                    title = stringResource(R.string.arena_section_enemies),
                    count = enemies.size,
                    modifier = Modifier.padding(top = 8.dp),
                )
            }
            items(enemies, key = { it.id }) { row ->
                ArenaRowCard(row = row, onClick = { onOpenPlayer(row) })
            }
        }

        item(key = "disclaimer") {
            Text(
                text = stringResource(R.string.arena_disclaimer),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = 8.dp),
            )
        }
    }
}

@Composable
private fun SummaryCard(roster: ArenaRoster, uiState: ArenaUiState) {
    SectionCard {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            if (uiState.isPreviousBattle) {
                PreviousBattleBanner()
            }

            roster.mapName?.let { map ->
                SummaryLine(
                    label = stringResource(R.string.arena_summary_map),
                    value = map,
                )
            }

            // An unmapped `matchGroup` is not claimed as a battle type.
            uiState.mode?.let { mode ->
                SummaryLine(
                    label = stringResource(R.string.arena_summary_mode),
                    value = stringResource(mode.labelRes()),
                )
            }

            val started = roster.startedAtText ?: StatFormat.dateTime(uiState.arenaModifiedAt)
            if (started != StatFormat.PLACEHOLDER) {
                SummaryLine(
                    label = stringResource(R.string.arena_summary_started),
                    value = started,
                )
            }

            if (ArenaModes.showsRandomStatsNote(uiState.mode)) {
                Text(
                    text = stringResource(R.string.arena_summary_stats_note),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            if (uiState.server == null) {
                Text(
                    text = stringResource(R.string.arena_server_prompt),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }
        }
    }
}

@Composable
private fun PreviousBattleBanner() {
    Surface(
        shape = MaterialTheme.shapes.medium,
        color = MaterialTheme.colorScheme.tertiaryContainer,
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(
                text = stringResource(R.string.arena_summary_previous),
                style = MaterialTheme.typography.titleSmall,
                color = MaterialTheme.colorScheme.onTertiaryContainer,
            )
            Text(
                text = stringResource(R.string.arena_summary_previous_message),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onTertiaryContainer,
            )
        }
    }
}

@Composable
private fun SummaryLine(label: String, value: String) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.Top,
    ) {
        Text(
            text = label,
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.width(16.dp))
        Text(
            text = value,
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = FontWeight.Medium,
            textAlign = TextAlign.End,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
    }
}

/**
 * One roster row, laid out like the iOS one: the tier on the left, then three
 * lines — ship name with the rating of the ship being played, nickname and clan
 * with the overall rating of the player, and a status line that carries the
 * stats once they arrive.
 *
 * TalkBack reads one merged description instead of the label, the rating, the
 * percentage and the battle count separately. The slots of `arena_row_a11y`
 * are the ones the iOS catalog documents: ship name, nickname, the rating of
 * the ship being played, win rate, battle count.
 */
@Composable
private fun ArenaRowCard(row: ArenaRow, onClick: () -> Unit) {
    // Until layer 1 answers, the row still shows which ship it is about.
    val shipName = row.ship?.name ?: stringResource(R.string.ship_unknown, row.shipId.toString())
    val shipRating = row.shipStats?.rating ?: PlayerRating.Unknown
    val playerRating = row.playerStats?.rating ?: PlayerRating.Unknown
    val stats = row.shipStats?.stats
    val a11y = stringResource(
        R.string.arena_row_a11y,
        shipName,
        row.nickname ?: StatFormat.PLACEHOLDER,
        row.shipCell.cellText(shipRating),
        stats?.let { StatFormat.percent(it.winRate, digits = 1) } ?: StatFormat.PLACEHOLDER,
        stats?.let { StatFormat.integer(it.battleCount) } ?: StatFormat.PLACEHOLDER,
    )

    Surface(
        // A row has nothing to open until its nickname has been resolved.
        onClick = onClick,
        enabled = row.accountId != null,
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 12.dp, vertical = 10.dp)
                .clearAndSetSemantics { contentDescription = a11y },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                text = row.ship?.tierLabel ?: StatFormat.PLACEHOLDER,
                style = MaterialTheme.typography.bodySmall,
                fontWeight = FontWeight.Bold,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.width(26.dp),
            )

            Column(
                modifier = Modifier.weight(1f),
                verticalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                ArenaRowLine(
                    leading = {
                        Text(
                            text = shipName,
                            style = MaterialTheme.typography.titleSmall,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    },
                    trailing = { ArenaRowRating(rating = shipRating) },
                )
                ArenaRowLine(
                    leading = {
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(
                                text = row.nickname ?: StatFormat.PLACEHOLDER,
                                style = MaterialTheme.typography.bodyMedium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f, fill = false),
                            )
                            row.clanTag?.let { tag ->
                                Text(
                                    text = tag,
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    maxLines = 1,
                                )
                            }
                        }
                    },
                    trailing = { ArenaRowRating(rating = playerRating) },
                )
                ArenaRowStatus(row = row)
            }
        }
    }
}

/**
 * One line of a roster row: the leading text takes what is left after the
 * trailing rating, so a long name is truncated instead of pushing the rating
 * out of the card.
 */
@Composable
private fun ArenaRowLine(
    leading: @Composable () -> Unit,
    trailing: @Composable () -> Unit,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(modifier = Modifier.weight(1f)) { leading() }
        Spacer(Modifier.width(8.dp))
        trailing()
    }
}

/** The rating of one cell: the number in its tier colour, "—" without one. */
@Composable
private fun ArenaRowRating(rating: PlayerRating) {
    Text(
        text = StatFormat.ratingText(rating),
        style = MaterialTheme.typography.labelLarge,
        fontWeight = FontWeight.Bold,
        color = ratingColor(rating.tier, isSystemInDarkTheme()),
        maxLines = 1,
    )
}

/**
 * The third line of a row: what the ship cell is doing, or — once loaded —
 * the ship type and nation with the battles and win rate of the ship.
 */
@Composable
private fun ArenaRowStatus(row: ArenaRow) {
    when (row.shipCell) {
        ArenaCellState.LOADING -> Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            CircularProgressIndicator(
                modifier = Modifier.size(12.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                strokeWidth = 1.5.dp,
            )
            ArenaRowStatusText(stringResource(R.string.arena_row_loading))
        }

        ArenaCellState.LOADED -> {
            val ship = row.ship
            // The type placeholder of the subtitle carries "type · nation"; a
            // ship the accounts could not name has no nation to show.
            val typeAndNation = if (ship != null) {
                "${stringResource(ship.typeLabelRes())} · ${stringResource(ship.nation.labelRes())}"
            } else {
                stringResource(R.string.ship_type_unknown)
            }
            val stats = row.shipStats?.stats
            ArenaRowStatusText(
                stats?.let {
                    stringResource(
                        R.string.player_ships_subtitle,
                        typeAndNation,
                        StatFormat.integer(it.battleCount),
                        StatFormat.percent(it.winRate, digits = 1),
                    )
                } ?: StatFormat.PLACEHOLDER,
            )
        }

        ArenaCellState.NO_STATS -> ArenaRowStatusText(stringResource(R.string.arena_row_no_stats))

        ArenaCellState.HIDDEN -> ArenaRowStatusIcon(
            imageVector = Icons.Outlined.VisibilityOff,
            text = stringResource(R.string.arena_row_hidden),
        )

        ArenaCellState.FAILED -> ArenaRowStatusIcon(
            imageVector = Icons.Outlined.WarningAmber,
            text = stringResource(R.string.arena_row_failed),
        )

        ArenaCellState.BOT -> ArenaRowStatusText(stringResource(R.string.arena_row_bot))
    }
}

@Composable
private fun ArenaRowStatusText(text: String) {
    Text(
        text = text,
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

@Composable
private fun ArenaRowStatusIcon(imageVector: ImageVector, text: String) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Icon(
            imageVector = imageVector,
            contentDescription = null,
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.size(14.dp),
        )
        ArenaRowStatusText(text)
    }
}

@Composable
private fun ArenaCellState.cellText(rating: PlayerRating): String = when (this) {
    ArenaCellState.LOADED -> StatFormat.ratingText(rating)
    ArenaCellState.LOADING -> stringResource(R.string.arena_row_loading)
    ArenaCellState.NO_STATS -> stringResource(R.string.arena_row_no_stats)
    ArenaCellState.HIDDEN -> stringResource(R.string.arena_row_hidden)
    ArenaCellState.FAILED -> stringResource(R.string.arena_row_failed)
    ArenaCellState.BOT -> stringResource(R.string.arena_row_bot)
}
