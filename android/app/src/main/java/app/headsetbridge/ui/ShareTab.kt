package app.headsetbridge.ui

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.headsetbridge.core.CoreBridge

/** Files, clipboard and texts with the PC: shown only while one of them is turned on. */
@Composable
internal fun ShareTab() {
    val ctx = LocalContext.current
    val s = CoreBridge.settings
    val files by s.fileSharing.collectAsStateWithLifecycle()
    val clip by s.clipboardSync.collectAsStateWithLifecycle()
    val sms by s.smsFromPc.collectAsStateWithLifecycle()
    val pc by CoreBridge.pcName.collectAsStateWithLifecycle()
    val name = pc ?: "your PC"

    if (files) FilesSection(name)

    Section("Clipboard") {
        ToggleRow("Clipboard sync", "Copy on one, paste on the other (text).", clip) { s.setClipboardSync(it) }
        if (clip) {
        val last by CoreBridge.lastClipShown.collectAsStateWithLifecycle()
        Text(
            last?.let { "Last synced: ${it.take(120)}" } ?: "Nothing synced yet. Text copied on $name arrives here at once; text you copy here goes to the PC when you open HeadsetBridge.",
            style = MaterialTheme.typography.bodySmall,
            color = Hb.Muted,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = { CoreBridge.sendClipboardIfNew(ctx) }) { Text("Send now") }
            OutlinedButton(onClick = {
                ctx.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("", ""))
            }) { Text("Clear") }
        }
        }
    }

    if (sms) Section("Texts from the PC") {
        ToggleRow(
            "Allow texts from the PC",
            "$name can send SMS through this phone (normal SMS charges apply). Write them from the phone's card on the PC.",
            true,
        ) { s.setSmsFromPc(it) }
    }
}
