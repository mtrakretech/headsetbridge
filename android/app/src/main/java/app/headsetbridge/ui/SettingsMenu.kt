package app.headsetbridge.ui

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.headsetbridge.R

internal enum class SettingsPage(val title: String, val hint: String, val glyph: String) {
    Streaming("Streaming", "Latency, smart pause, auto-connect", "▶"),
    Sound("Sound & silence", "Silent phone, PC sounds, animation", "♪"),
    Notifications("Notifications & calls", "Forward alerts and calls to the PC", "✉"),
    Share("Share & sync", "Files, clipboard, texts from the PC", "⇄"),
    Automatic("Automatic", "Offer to stream, stop when away", "⟳"),
    Appearance("Appearance", "Themes, colours, roundness", "◐"),
    Backup("Backup", "Save or restore settings and pairing", "⛁"),
    Advanced("Advanced", "Diagnostics and resets", "⚙"),
    About("About & updates", "Developer, contact, check for updates", "ⓘ"),
}

/** The settings home: one card of groups, each opening its own page. */
@Composable
internal fun SettingsMenu(onOpen: (SettingsPage) -> Unit) {
    val groups = listOf(
        listOf(SettingsPage.Streaming, SettingsPage.Sound, SettingsPage.Notifications),
        listOf(SettingsPage.Share, SettingsPage.Automatic),
        listOf(SettingsPage.Appearance, SettingsPage.Backup, SettingsPage.Advanced),
        listOf(SettingsPage.About),
    )
    for (g in groups) {
        Column(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(Hb.radius * 1.4f)).background(Hb.Surface)
                .border(1.dp, Hb.Outline, RoundedCornerShape(Hb.radius * 1.4f)),
        ) {
            g.forEachIndexed { i, p ->
                if (i > 0) HorizontalDivider(color = Hb.Outline, modifier = Modifier.padding(start = 68.dp))
                Row(
                    Modifier.fillMaxWidth().clickable { onOpen(p) }.padding(horizontal = 16.dp, vertical = 14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(
                        Modifier.size(38.dp).clip(RoundedCornerShape(12.dp)).background(Hb.Accent1.copy(alpha = 0.15f)),
                        contentAlignment = Alignment.Center,
                    ) { Text(p.glyph, color = Hb.Accent1, style = MaterialTheme.typography.titleMedium) }
                    Spacer(Modifier.width(14.dp))
                    Column(Modifier.weight(1f)) {
                        Text(p.title, style = MaterialTheme.typography.titleMedium, color = Hb.Text)
                        Text(p.hint, style = MaterialTheme.typography.bodySmall, color = Hb.Muted)
                    }
                    Text("›", style = MaterialTheme.typography.headlineSmall, color = Hb.Muted)
                }
            }
        }
    }
}

@Composable
internal fun PageHeader(page: SettingsPage, onBack: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Hb.radius)).clickable(onClick = onBack).padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("‹", style = MaterialTheme.typography.headlineMedium, color = Hb.Accent1)
        Spacer(Modifier.width(10.dp))
        Text(page.title, style = MaterialTheme.typography.titleLarge, color = Hb.Text, fontWeight = FontWeight.SemiBold)
    }
}

/** Who made the app and how to reach them. */
internal object Developer {
    const val NAME = "MTR"
    const val ROLE = "Developer of HeadsetBridge"
    /** International format, digits only (e.g. 9665XXXXXXXX). Empty hides the WhatsApp button. */
    const val WHATSAPP = "9647502156167"
    const val GITHUB = "https://github.com/mtrakretech/headsetbridge"
}

@Composable
internal fun AboutSection() {
    val ctx = LocalContext.current
    fun open(url: String) = runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    Section("Developer") {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Image(
                painterResource(R.drawable.developer),
                "Developer photo",
                contentScale = ContentScale.Crop,
                modifier = Modifier.size(72.dp).clip(CircleShape).border(2.dp, Hb.Accent1, CircleShape),
            )
            Spacer(Modifier.width(16.dp))
            Column {
                Text(Developer.NAME, style = MaterialTheme.typography.titleLarge, color = Hb.Text)
                Text(Developer.ROLE, style = MaterialTheme.typography.bodySmall, color = Hb.Muted)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (Developer.WHATSAPP.isNotEmpty()) {
                androidx.compose.material3.Button(
                    onClick = { open("https://wa.me/${Developer.WHATSAPP}") },
                    colors = androidx.compose.material3.ButtonDefaults.buttonColors(containerColor = androidx.compose.ui.graphics.Color(0xFF25D366)),
                ) { Text("WhatsApp", color = androidx.compose.ui.graphics.Color.White) }
            }
            androidx.compose.material3.OutlinedButton(onClick = { open(Developer.GITHUB) }) { Text("GitHub") }
        }
    }
}
