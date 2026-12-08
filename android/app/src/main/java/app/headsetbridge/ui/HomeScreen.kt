package app.headsetbridge.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.headsetbridge.core.CoreBridge
import app.headsetbridge.core.PairedPcStore
import uniffi.hb_core_ffi.ConnState
import uniffi.hb_core_ffi.LatencyMode

/** Phase-1 screen: functional, Material 3. The full expressive design comes in Phase 4. */
@Composable
fun HomeScreen(onStartStreaming: () -> Unit, onStopStreaming: () -> Unit) {
    val state by CoreBridge.state.collectAsStateWithLifecycle()
    val streaming by CoreBridge.streaming.collectAsStateWithLifecycle()
    val saved = remember { CoreBridge.savedPc() }
    var host by remember { mutableStateOf(saved?.host.orEmpty()) }
    var port by remember { mutableStateOf((saved?.port ?: PairedPcStore.DEFAULT_PORT).toString()) }
    var mode by remember { mutableStateOf(CoreBridge.mode) }
    val click = remember { LatencyClick() }
    DisposableEffect(Unit) { onDispose { click.release() } }

    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        Column(
            Modifier.safeDrawingPadding().padding(20.dp).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Text("HeadsetBridge", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.SemiBold)
            Text("Hear your phone in your PC's headset.", style = MaterialTheme.typography.bodyMedium)

            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(statusText(state), style = MaterialTheme.typography.titleMedium)
                    if (state is ConnState.AwaitingApproval) {
                        Text("Approve on your PC if it shows this code:")
                        Text((state as ConnState.AwaitingApproval).code, fontSize = 36.sp, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.Bold)
                    }
                }
            }

            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("PC", style = MaterialTheme.typography.titleMedium)
                    OutlinedTextField(host, { host = it.trim() }, label = { Text("PC address (shown in the PC app)") }, singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri), modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(port, { port = it.filter(Char::isDigit) }, label = { Text("Port") }, singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), modifier = Modifier.fillMaxWidth())
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = { CoreBridge.connect(host, port.toIntOrNull() ?: PairedPcStore.DEFAULT_PORT) }, enabled = host.isNotBlank()) {
                            Text("Connect")
                        }
                        TextButton(onClick = { CoreBridge.forgetPc(); host = "" }) { Text("Forget PC") }
                    }
                }
            }

            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Latency", style = MaterialTheme.typography.titleMedium)
                    val modes = listOf(LatencyMode.LOW to "Low", LatencyMode.BALANCED to "Balanced", LatencyMode.STABLE to "Stable")
                    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                        modes.forEachIndexed { i, (m, label) ->
                            SegmentedButton(
                                selected = mode == m,
                                onClick = { mode = m; CoreBridge.mode = m },
                                enabled = !streaming,
                                shape = SegmentedButtonDefaults.itemShape(i, modes.size),
                            ) { Text(label) }
                        }
                    }
                }
            }

            if (streaming) {
                Button(onClick = onStopStreaming, modifier = Modifier.fillMaxWidth()) { Text("Stop streaming") }
            } else {
                Button(onClick = onStartStreaming, modifier = Modifier.fillMaxWidth(), enabled = state is ConnState.Connected) {
                    Text("Start streaming")
                }
            }
            FilledTonalButton(onClick = { click.fire() }, enabled = streaming, modifier = Modifier.fillMaxWidth()) {
                Text("Latency test (click)")
            }
            Text("Play anything on your phone: it comes out of your PC's headset. Calls and notification sounds stay on the phone.",
                style = MaterialTheme.typography.bodySmall)
        }
    }
}

private fun statusText(s: ConnState): String = when (s) {
    is ConnState.Idle -> "Not connected"
    is ConnState.Connecting -> "Connecting…"
    is ConnState.AwaitingApproval -> "Waiting for approval on your PC"
    is ConnState.Connected -> "Connected · ${"%.0f".format(s.rttMs)} ms round trip"
    is ConnState.Disconnected -> "Connection lost, retrying…"
    is ConnState.Rejected -> "Your PC rejected this phone"
}
