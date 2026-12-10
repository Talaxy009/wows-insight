package com.talaxy.wowsinsight.ui.arena

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.talaxy.wowsinsight.R
import com.talaxy.wowsinsight.data.bridge.CleartextGuard
import com.talaxy.wowsinsight.data.bridge.DiscoveredBridge
import com.talaxy.wowsinsight.data.bridge.PairingInfo
import com.talaxy.wowsinsight.data.bridge.PairingKey
import com.talaxy.wowsinsight.ui.util.resolve

/**
 * The pairing sheet: pick a PC found over mDNS (which only fills the address
 * and the port — the pairing key is never advertised) or type everything by
 * hand.
 *
 * The address is validated locally so the app never builds a cleartext request
 * for a host outside the local network.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PairingSheet(
    uiState: ArenaUiState,
    onDismiss: () -> Unit,
    onStartDiscovery: () -> Unit,
    onStopDiscovery: () -> Unit,
    onSubmit: (host: String, port: Int, token: String) -> Unit,
) {
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var host by rememberSaveable { mutableStateOf("") }
    var port by rememberSaveable { mutableStateOf(PairingInfo.DEFAULT_PORT.toString()) }
    var key by rememberSaveable { mutableStateOf("") }
    var localError by remember { mutableStateOf<Int?>(null) }

    DisposableEffect(Unit) {
        onStartDiscovery()
        onDispose { onStopDiscovery() }
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .imePadding()
                .padding(horizontal = 20.dp)
                .padding(bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                text = stringResource(R.string.arena_connect),
                style = MaterialTheme.typography.titleLarge,
            )

            DiscoveredSection(
                bridges = uiState.discovered,
                isDiscovering = uiState.isDiscovering,
                onPick = { bridge ->
                    bridge.host?.let { host = it }
                    port = bridge.port.toString()
                    localError = null
                },
            )

            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)

            Text(
                text = stringResource(R.string.arena_pair_manual),
                style = MaterialTheme.typography.titleSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )

            OutlinedTextField(
                value = host,
                onValueChange = { host = it; localError = null },
                label = { Text(stringResource(R.string.arena_pair_host)) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = port,
                onValueChange = { port = it; localError = null },
                label = { Text(stringResource(R.string.arena_pair_port)) },
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = key,
                // Digits only, at most four: the field cannot hold anything the
                // bridge would reject as malformed.
                onValueChange = { typed ->
                    key = typed.filter { it in '0'..'9' }.take(PairingKey.LENGTH)
                    localError = null
                },
                label = { Text(stringResource(R.string.arena_pair_token)) },
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                modifier = Modifier.fillMaxWidth(),
            )

            val error = localError?.let { stringResource(it) } ?: uiState.pairingError?.resolve()
            if (error != null) {
                Text(
                    text = error,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (uiState.isPairing) {
                    CircularProgressIndicator(modifier = Modifier.heightIn(max = 24.dp))
                }
                TextButton(onClick = onDismiss) {
                    Text(stringResource(R.string.common_cancel))
                }
                Button(
                    enabled = !uiState.isPairing,
                    onClick = {
                        val trimmedHost = host.trim()
                        val parsedPort = port.trim().toIntOrNull()
                        val pairingKey = PairingKey.normalize(key)
                        when {
                            !CleartextGuard.allowsCleartext(trimmedHost) ->
                                localError = R.string.arena_pair_error_host

                            parsedPort == null || parsedPort !in 1..65_535 ->
                                localError = R.string.arena_pair_error_port

                            pairingKey == null -> localError = R.string.arena_pair_error_token

                            else -> {
                                localError = null
                                onSubmit(trimmedHost, parsedPort, pairingKey)
                            }
                        }
                    },
                ) {
                    Text(stringResource(R.string.arena_pair_submit))
                }
            }
        }
    }
}

@Composable
private fun DiscoveredSection(
    bridges: List<DiscoveredBridge>,
    isDiscovering: Boolean,
    onPick: (DiscoveredBridge) -> Unit,
) {
    Text(
        text = stringResource(R.string.arena_pair_discovered),
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )

    when {
        bridges.isNotEmpty() -> LazyColumn(
            modifier = Modifier.heightIn(max = 180.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            items(bridges, key = { "${it.instanceName}-${it.host}-${it.port}" }) { bridge ->
                Surface(
                    onClick = { onPick(bridge) },
                    shape = MaterialTheme.shapes.medium,
                    color = MaterialTheme.colorScheme.surfaceContainerLow,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp)) {
                        Text(
                            text = bridge.name ?: bridge.instanceName,
                            style = MaterialTheme.typography.bodyLarge,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = listOfNotNull(bridge.host, bridge.port.toString())
                                .joinToString(" · "),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }

        isDiscovering -> Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            CircularProgressIndicator(modifier = Modifier.heightIn(max = 18.dp))
            Text(
                text = stringResource(R.string.arena_pair_searching),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        else -> Text(
            text = stringResource(R.string.arena_pair_none),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}
