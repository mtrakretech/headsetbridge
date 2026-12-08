package app.headsetbridge.ui

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** An accent pair: main color and the second color of its gradients. */
data class Accent(val name: String, val main: Color, val second: Color)

/** Brand palette, shared with the PC app. The accent follows the user's choice. */
object Hb {
    val accents = listOf(
        Accent("Violet", Color(0xFF7C5CFF), Color(0xFF22D3EE)),
        Accent("Ocean", Color(0xFF3B82F6), Color(0xFF2DD4BF)),
        Accent("Emerald", Color(0xFF10B981), Color(0xFFA3E635)),
        Accent("Sunset", Color(0xFFF97316), Color(0xFFF43F5E)),
        Accent("Rose", Color(0xFFEC4899), Color(0xFFA78BFA)),
        Accent("Gold", Color(0xFFEAB308), Color(0xFFF97316)),
    )

    /** Index into [accents]; a Compose state, so every screen recolors when it changes. */
    var accentIndex by mutableIntStateOf(0)

    val accent: Accent get() = accents[accentIndex.coerceIn(accents.indices)]
    val Accent1: Color get() = accent.main
    val Accent2: Color get() = accent.second

    val Bg = Color(0xFF0B0D12)
    val Surface = Color(0xFF161A22)
    val SurfaceHi = Color(0xFF1F242E)
    val Outline = Color(0xFF2A303C)
    val Text = Color(0xFFEAECF2)
    val Muted = Color(0xFF8C94A6)
    val Ok = Color(0xFF34D399)
    val Warn = Color(0xFFF59E0B)
    val Danger = Color(0xFFF43F5E)

    /** A dark tint of the accent, for hero backgrounds. */
    val HeroTop: Color get() = Accent1.copy(alpha = 0.22f).compositeOver(Surface)
}

@Composable
fun HbTheme(accent: Int = 0, content: @Composable () -> Unit) {
    Hb.accentIndex = accent
    val a = Hb.accent
    val colors = darkColorScheme(
        primary = a.main,
        onPrimary = Color.White,
        primaryContainer = a.main.copy(alpha = 0.3f).compositeOver(Hb.Bg),
        onPrimaryContainer = Color.White,
        secondary = a.second,
        onSecondary = Color(0xFF0B0D12),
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
