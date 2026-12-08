package app.headsetbridge.ui

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Brand palette, shared with the PC app. */
object Hb {
    val Violet = Color(0xFF7C5CFF)
    val Cyan = Color(0xFF22D3EE)
    val Bg = Color(0xFF0D0F14)
    val Surface = Color(0xFF181C25)
    val SurfaceHi = Color(0xFF20252F)
    val Outline = Color(0xFF2A303C)
    val Text = Color(0xFFEAECF2)
    val Muted = Color(0xFF8C94A6)
    val Ok = Color(0xFF34D399)
    val Warn = Color(0xFFF59E0B)
    val Danger = Color(0xFFF43F5E)
}

private val colors = darkColorScheme(
    primary = Hb.Violet,
    onPrimary = Color.White,
    primaryContainer = Color(0xFF2B2360),
    onPrimaryContainer = Color(0xFFE2DBFF),
    secondary = Hb.Cyan,
    onSecondary = Color(0xFF00222A),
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

@Composable
fun HbTheme(content: @Composable () -> Unit) {
    val base = Typography()
    MaterialTheme(
        colorScheme = colors,
        typography = base.copy(
            headlineMedium = base.headlineMedium.copy(fontWeight = FontWeight.SemiBold, letterSpacing = (-0.5).sp),
            titleLarge = base.titleLarge.copy(fontWeight = FontWeight.SemiBold),
            titleMedium = base.titleMedium.copy(fontWeight = FontWeight.SemiBold),
        ),
        shapes = Shapes(small = RoundedCornerShape(12.dp), medium = RoundedCornerShape(20.dp), large = RoundedCornerShape(28.dp)),
        content = content,
    )
}
