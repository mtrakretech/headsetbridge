package app.headsetbridge.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.text.format.DateUtils
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.headsetbridge.core.ClipHistory
import app.headsetbridge.core.CoreBridge

/** Full clipboard manager: search, copy again, send to the PC, pin, delete, clear. */
@Composable
internal fun ClipboardPage(onBack: () -> Unit) {
    val ctx = LocalContext.current
    val all by ClipHistory.items.collectAsStateWithLifecycle()
    var q by rememberSaveable { mutableStateOf("") }
    val shown = ClipHistory.sorted(all).filter { q.isBlank() || it.text.contains(q, ignoreCase = true) }
    fun copy(t: String) {
        ctx.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("HeadsetBridge", t))
        Toast.makeText(ctx, "Copied", Toast.LENGTH_SHORT).show()
    }

    BackRow("Clipboard", onBack)
    OutlinedTextField(q, { q = it }, Modifier.fillMaxWidth(), placeholder = { Text("Search") }, singleLine = true)
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("${all.size} items · ${all.count { it.pinned }} pinned", style = MaterialTheme.typography.bodySmall, color = Hb.Muted, modifier = Modifier.weight(1f))
        TextButton(onClick = { ClipHistory.clearUnpinned() }, enabled = all.any { !it.pinned }) { Text("Clear unpinned") }
    }
    if (shown.isEmpty()) {
        Text(
            if (all.isEmpty()) "Nothing yet. Text copied on the PC, or copied here before opening HeadsetBridge, shows up here." else "No match.",
            style = MaterialTheme.typography.bodyMedium, color = Hb.Muted, modifier = Modifier.padding(vertical = 24.dp),
        )
    }
    for (c in shown) {
        Column(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(Hb.radius * 1.4f)).background(Hb.Surface)
                .border(1.dp, if (c.pinned) Hb.Accent1.copy(alpha = 0.6f) else Hb.Outline, RoundedCornerShape(Hb.radius * 1.4f))
                .clickable { copy(c.text) }.padding(start = 16.dp, end = 6.dp, top = 12.dp, bottom = 2.dp),
        ) {
            Text(c.text, style = MaterialTheme.typography.bodyMedium, color = Hb.Text, maxLines = 4, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(end = 10.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    (if (c.pinned) "📌 " else "") + (if (c.fromPc) "From PC" else "From phone") + " · " +
                        DateUtils.getRelativeTimeSpanString(c.time, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS),
                    style = MaterialTheme.typography.labelSmall, color = Hb.Muted, maxLines = 1, modifier = Modifier.weight(1f),
                )
                TextButton(onClick = { CoreBridge.sendClipText(c.text) }) { Text("To PC") }
                TextButton(onClick = { ClipHistory.togglePin(c.id) }) { Text(if (c.pinned) "Unpin" else "Pin") }
                TextButton(onClick = { ClipHistory.remove(c.id) }) { Text("Delete", color = Hb.Danger) }
            }
        }
    }
}

@Composable
internal fun BackRow(title: String, onBack: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Hb.radius)).clickable(onClick = onBack).padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Start,
    ) {
        Text("‹", style = MaterialTheme.typography.headlineMedium, color = Hb.Accent1)
        Spacer(Modifier.width(10.dp))
        Text(title, style = MaterialTheme.typography.titleLarge, color = Hb.Text)
    }
}
