package app.headsetbridge.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.headsetbridge.core.ClipHistory
import app.headsetbridge.core.CoreBridge

/** Files, clipboard and texts with the PC. */
@Composable
internal fun ShareTab() {
    val ctx = LocalContext.current
    val s = CoreBridge.settings
    val files by s.fileSharing.collectAsStateWithLifecycle()
    val clip by s.clipboardSync.collectAsStateWithLifecycle()
    val sms by s.smsFromPc.collectAsStateWithLifecycle()
    val pc by CoreBridge.pcName.collectAsStateWithLifecycle()
    val history by ClipHistory.items.collectAsStateWithLifecycle()
    val name = pc ?: "your PC"
    var manager by rememberSaveable { mutableStateOf(false) }
    BackHandler(manager) { manager = false }
    if (manager) {
        ClipboardPage { manager = false }
        return
    }

    if (files) FilesSection(name)

    Section("Clipboard") {
        ToggleRow("Clipboard sync", "Copy on one, paste on the other.", clip) { s.setClipboardSync(it) }
        val last = history.maxByOrNull { it.time }?.text
        if (last != null) {
            Text("Last: $last", style = MaterialTheme.typography.bodySmall, color = Hb.Muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { manager = true }, modifier = Modifier.weight(1f)) { Text("History (${history.size})", maxLines = 1) }
            OutlinedButton(onClick = { CoreBridge.sendClipboardIfNew(ctx) }, enabled = clip, modifier = Modifier.weight(1f)) { Text("Send now", maxLines = 1) }
        }
    }

    if (sms) Section("Texts from the PC") {
        ToggleRow("Texts from PC", "$name can send SMS through this phone.", true) { s.setSmsFromPc(it) }
    }
}
