package app.headsetbridge.ui

import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.headsetbridge.core.CoreBridge
import app.headsetbridge.core.FileTransfer
import app.headsetbridge.core.Files

/** Send files to the PC, and the recent transfers both ways. */
@Composable
internal fun FilesSection(pcName: String) {
    val ctx = LocalContext.current
    val list by Files.list.collectAsStateWithLifecycle()
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) Files.send(ctx, uris)
    }
    Section("Files") {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "Send files to $pcName, or use Share → Send to PC in any app. Files from the PC land in Downloads/HeadsetBridge.",
                style = MaterialTheme.typography.bodySmall,
                color = Hb.Muted,
                modifier = Modifier.weight(1f),
            )
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp())) {
            Button(
                onClick = { pick.launch(arrayOf("*/*")) },
                colors = ButtonDefaults.buttonColors(containerColor = Hb.Accent1, contentColor = Hb.OnAccent),
            ) { Text("Send files…") }
            if (list.any { !it.active }) TextButton(onClick = { Files.clearFinished() }) { Text("Clear list", color = Hb.Muted) }
        }
        for (t in list.take(6)) TransferRow(t) { uri ->
            val open = Intent(Intent.ACTION_VIEW).setDataAndType(uri, ctx.contentResolver.getType(uri) ?: "*/*")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            runCatching { ctx.startActivity(Intent.createChooser(open, t.name)) }
        }
    }
}

@Composable
private fun TransferRow(t: FileTransfer, onOpen: (android.net.Uri) -> Unit) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(4.dp())) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(if (t.outgoing) "↑" else "↓", color = Hb.Accent2)
            Text(" ${t.name}", style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
            when {
                t.active -> TextButton(onClick = { if (t.outgoing) CoreBridge.cancelFile(t.id) }, enabled = t.outgoing) { Text("Cancel", color = Hb.Muted) }
                t.savedUri != null -> TextButton(onClick = { onOpen(t.savedUri) }) { Text("Open") }
            }
        }
        val (text, color) = when {
            t.error != null -> t.error to Hb.Warn
            t.savedUri != null -> "${human(t.size)} · saved" to Hb.Ok
            !t.active -> "${human(t.size)} · sent" to Hb.Ok
            else -> "${human(t.done)} of ${human(t.size)}" to Hb.Muted
        }
        Text(text, style = MaterialTheme.typography.bodySmall, color = color)
        if (t.active && t.size > 0) LinearProgressIndicator(progress = { t.done.toFloat() / t.size }, modifier = Modifier.fillMaxWidth(), color = Hb.Accent1)
    }
}

internal fun human(b: Long): String = when {
    b < 1_000 -> "$b B"
    b < 1_000_000 -> "${b / 1_000} KB"
    b < 1_000_000_000 -> String.format(java.util.Locale.US, "%.1f MB", b / 1e6)
    else -> String.format(java.util.Locale.US, "%.2f GB", b / 1e9)
}

private fun Int.dp() = androidx.compose.ui.unit.Dp(this.toFloat())
