package app.headsetbridge.ui

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.headsetbridge.core.Look

fun Long.color(): Color = Color(this.toInt())

/** The palette, derived from the user's [Look] (same model as the PC app). A Compose state: changing it recolors everything. */
object Hb {
    var look by mutableStateOf(Look.default)

    private val light get() = look.isLight
    private fun mix(a: Color, b: Color, t: Float) = lerp(a, b, t)

    val Accent1: Color get() = look.accent.color()
    val Accent2: Color get() = look.accent2.color()
    /** Text and icons drawn on the accent: black or white, whichever reads better. */
    val OnAccent: Color get() = if (Look.luminance(look.accent) > 0.45) Color(0xFF0B0D12) else Color.White
    val Bg: Color get() = look.background.color().copy(alpha = 1f)
    val Surface: Color get() = look.surface.color().compositeOver(Bg)
    val SurfaceHi: Color get() = mix(Surface, Text, 0.06f)
    val Outline: Color get() = mix(Surface, Text, 0.12f)
    val Text: Color get() = look.text.color()
    val Muted: Color get() = mix(Text, Bg, 0.42f)
    val Ok: Color get() = if (light) Color(0xFF0F9F6E) else Color(0xFF34D399)
    val Warn: Color get() = if (light) Color(0xFFB45309) else Color(0xFFF59E0B)
    val Danger: Color get() = if (light) Color(0xFFDC2626) else Color(0xFFF43F5E)

    /** Big buttons and the logo: the accent gradient, or flat accent when gradients are off. */
    val AccentBrush: Brush get() = if (look.gradients) Brush.linearGradient(listOf(Accent1, Accent2)) else Brush.linearGradient(listOf(Accent1, Accent1))

    /** A soft tint of the accent, for hero backgrounds. */
    val HeroTop: Color get() = Accent1.copy(alpha = if (light) 0.12f else 0.20f).compositeOver(Surface)

    val radius get() = look.radius.dp
}

@Composable
fun HbTheme(look: Look = Look.default, content: @Composable () -> Unit) {
    Hb.look = look
    val base = if (look.isLight) lightColorScheme() else darkColorScheme()
    val colors = base.copy(
        primary = Hb.Accent1,
        onPrimary = Hb.OnAccent,
        primaryContainer = Hb.Accent1.copy(alpha = 0.25f).compositeOver(Hb.Bg),
        onPrimaryContainer = Hb.Text,
        secondary = Hb.Accent2,
        onSecondary = Hb.Bg,
        background = Hb.Bg,
        onBackground = Hb.Text,
        surface = Hb.Surface,
        onSurface = Hb.Text,
        surfaceVariant = Hb.SurfaceHi,
        onSurfaceVariant = Hb.Muted,
        surfaceContainerLowest = Hb.Bg,
        surfaceContainerLow = Hb.Surface,
        surfaceContainer = Hb.Surface,
        surfaceContainerHigh = Hb.SurfaceHi,
        surfaceContainerHighest = Hb.Outline,
        outline = Hb.Outline,
        outlineVariant = Hb.Outline,
        error = Hb.Danger,
    )
    val t = Typography()
    val r = look.radius
    MaterialTheme(
        colorScheme = colors,
        typography = t.copy(
            headlineMedium = t.headlineMedium.copy(fontWeight = FontWeight.SemiBold, letterSpacing = (-0.5).sp),
            titleLarge = t.titleLarge.copy(fontWeight = FontWeight.SemiBold),
            titleMedium = t.titleMedium.copy(fontWeight = FontWeight.SemiBold),
        ),
        shapes = Shapes(
            small = RoundedCornerShape((r * 0.6f).dp),
            medium = RoundedCornerShape(r.dp),
            large = RoundedCornerShape((r * 1.4f).dp),
        ),
        content = content,
    )
}
