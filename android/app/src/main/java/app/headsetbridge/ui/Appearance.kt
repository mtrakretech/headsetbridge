package app.headsetbridge.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.headsetbridge.core.CoreBridge
import app.headsetbridge.core.Look

/** Themes, every color with transparency, roundness and gradients. Same model as the PC app. */
@Composable
internal fun AppearanceSection() {
    val s = CoreBridge.settings
    val look by s.look.collectAsStateWithLifecycle()
    var editing by remember { mutableStateOf<String?>(null) }

    Section("Appearance") {
        Text("Theme", style = MaterialTheme.typography.titleMedium)
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Look.presets.forEach { p -> PresetTile(p, p.preset == look.preset) { s.setLook(p.copy(radius = look.radius)) } }
        }
        Spacer(Modifier.height(4.dp))
        Text("Colors", style = MaterialTheme.typography.titleMedium)
        val rows = listOf("Accent" to look.accent, "Second accent" to look.accent2, "Background" to look.background, "Cards" to look.surface, "Text" to look.text)
        rows.forEach { (name, c) -> ColorRow(name, c) { editing = name } }

        Text("Roundness  ${look.radius} dp", style = MaterialTheme.typography.bodyMedium)
        Slider(
            look.radius.toFloat(), { s.setLook(look.copy(radius = it.toInt())) }, valueRange = 0f..24f,
            colors = SliderDefaults.colors(thumbColor = Hb.Accent1, activeTrackColor = Hb.Accent1, inactiveTrackColor = Hb.Outline),
        )
        ToggleRow("Gradients", "Blend the two accents on buttons and the logo.", look.gradients) { s.setLook(look.copy(gradients = it)) }
        TextButton({ s.setLook(Look.preset(look.preset) ?: Look.default) }) { Text("Reset ${look.preset}", color = Hb.Accent1) }
    }

    editing?.let { name ->
        val start = when (name) {
            "Accent" -> look.accent; "Second accent" -> look.accent2; "Background" -> look.background; "Cards" -> look.surface; else -> look.text
        }
        ColorPicker(name, start, onDismiss = { editing = null }) { v ->
            val custom = look.copy(preset = "Custom")
            s.setLook(
                when (name) {
                    "Accent" -> custom.copy(accent = v); "Second accent" -> custom.copy(accent2 = v); "Background" -> custom.copy(background = v)
                    "Cards" -> custom.copy(surface = v); else -> custom.copy(text = v)
                },
            )
            editing = null
        }
    }
}

@Composable
private fun PresetTile(p: Look, selected: Boolean, onClick: () -> Unit) {
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Box(
            Modifier.size(64.dp, 48.dp).clip(RoundedCornerShape(12.dp)).background(p.background.color().copy(alpha = 1f))
                .border(if (selected) 2.dp else 1.dp, if (selected) Hb.Accent1 else Hb.Outline, RoundedCornerShape(12.dp))
                .clickable(onClick = onClick).padding(8.dp),
        ) {
            Box(Modifier.fillMaxWidth().height(10.dp).clip(RoundedCornerShape(4.dp)).background(p.surface.color().copy(alpha = 1f)))
            Box(
                Modifier.align(Alignment.BottomStart).size(30.dp, 10.dp).clip(RoundedCornerShape(5.dp))
                    .background(Brush.linearGradient(listOf(p.accent.color(), p.accent2.color()))),
            )
        }
        Text(p.preset, style = MaterialTheme.typography.labelSmall, color = if (selected) Hb.Text else Hb.Muted, modifier = Modifier.padding(top = 4.dp))
    }
}

@Composable
private fun ColorRow(name: String, c: Long, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Hb.radius)).clickable(onClick = onClick).padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Swatch(c, 32)
        Spacer(Modifier.width(12.dp))
        Text(name, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
        Text(Look.toHex(c), style = MaterialTheme.typography.bodyMedium, color = Hb.Muted, fontFamily = FontFamily.Monospace)
    }
}

/** A color chip over a checkerboard, so transparency shows. */
@Composable
private fun Swatch(c: Long, size: Int) {
    Box(
        Modifier.size(size.dp).clip(CircleShape)
            .background(Brush.linearGradient(listOf(Color(0xFFBFBFBF), Color(0xFFBFBFBF), Color.White, Color.White), start = androidx.compose.ui.geometry.Offset.Zero, end = androidx.compose.ui.geometry.Offset(8f, 8f), tileMode = androidx.compose.ui.graphics.TileMode.Repeated))
            .background(c.color()).border(1.dp, Hb.Outline, CircleShape),
    )
}

/** Hue, saturation, brightness and opacity sliders plus a hex field (#RRGGBB or #RRGGBBAA). */
@Composable
private fun ColorPicker(title: String, start: Long, onDismiss: () -> Unit, onPick: (Long) -> Unit) {
    val hsv = remember { FloatArray(3).also { android.graphics.Color.colorToHSV(start.toInt(), it) } }
    var h by remember { mutableFloatStateOf(hsv[0]) }
    var sat by remember { mutableFloatStateOf(hsv[1]) }
    var v by remember { mutableFloatStateOf(hsv[2]) }
    var a by remember { mutableFloatStateOf(((start ushr 24) and 0xFF) / 255f) }
    val current = (Color.hsv(h, sat, v, a).toArgb().toLong() and 0xFFFFFFFFL)
    var hex by remember(current) { mutableStateOf(Look.toHex(current)) }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = Hb.Surface,
        title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Box(Modifier.fillMaxWidth().height(56.dp).clip(RoundedCornerShape(Hb.radius)).background(current.color()).border(1.dp, Hb.Outline, RoundedCornerShape(Hb.radius)))
                Channel("Hue", h / 360f, Brush.horizontalGradient((0..6).map { Color.hsv(it * 60f % 360f, 1f, 1f) })) { h = it * 360f }
                Channel("Saturation", sat, Brush.horizontalGradient(listOf(Color.hsv(h, 0f, v), Color.hsv(h, 1f, v)))) { sat = it }
                Channel("Brightness", v, Brush.horizontalGradient(listOf(Color.Black, Color.hsv(h, sat, 1f)))) { v = it }
                Channel("Opacity", a, Brush.horizontalGradient(listOf(Color.hsv(h, sat, v, 0f), Color.hsv(h, sat, v)))) { a = it }
                OutlinedTextField(
                    hex,
                    { t ->
                        hex = t
                        Look.parseHex(t)?.let { p ->
                            val f = FloatArray(3).also { android.graphics.Color.colorToHSV(p.toInt(), it) }
                            h = f[0]; sat = f[1]; v = f[2]; a = ((p ushr 24) and 0xFF) / 255f
                        }
                    },
                    label = { Text("Hex  #RRGGBB or #RRGGBBAA") },
                    singleLine = true,
                    textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = { TextButton({ onPick(current) }) { Text("Use color", color = Hb.Accent1) } },
        dismissButton = { TextButton(onDismiss) { Text("Cancel", color = Hb.Muted) } },
    )
}

@Composable
private fun Channel(label: String, value: Float, track: Brush, onChange: (Float) -> Unit) {
    Column {
        Text("$label  ${(value * 100).toInt()}%", style = MaterialTheme.typography.bodySmall, color = Hb.Muted)
        Box(contentAlignment = Alignment.Center) {
            Box(Modifier.fillMaxWidth().padding(horizontal = 10.dp).height(10.dp).clip(RoundedCornerShape(5.dp)).background(track))
            Slider(
                value, onChange,
                colors = SliderDefaults.colors(thumbColor = Color.White, activeTrackColor = Color.Transparent, inactiveTrackColor = Color.Transparent),
            )
        }
    }
}
