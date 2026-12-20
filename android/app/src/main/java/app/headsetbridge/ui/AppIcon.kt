package app.headsetbridge.ui

import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.drawable.Icon
import android.net.Uri
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import app.headsetbridge.MainActivity
import app.headsetbridge.R
import kotlinx.coroutines.flow.MutableStateFlow
import java.io.File

/** The icon shown in the app's header: the built-in glyph or the user's own picture, sized and tinted. */
object AppIcon {
    enum class Tint(val label: String) { Original("Original"), Accent("Accent"), White("White"), Mono("Grey") }
    data class Look(val version: Int, val sizeDp: Int, val tint: Tint)

    private const val PREFS = "app_icon"
    val look = MutableStateFlow(Look(0, 28, Tint.Original))
    private var bitmap: Bitmap? = null

    private fun file(ctx: Context) = File(ctx.filesDir, "custom_icon.png")

    fun init(ctx: Context) {
        val p = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        bitmap = file(ctx).takeIf { it.exists() }?.let { BitmapFactory.decodeFile(it.path) }
        look.value = Look(1, p.getInt("size", 28), runCatching { Tint.valueOf(p.getString("tint", "Original")!!) }.getOrDefault(Tint.Original))
    }

    fun custom(): Bitmap? = bitmap

    /** Reads a PNG, JPG or WebP, scales it to at most 512 px and keeps it as the custom icon. */
    fun setImage(ctx: Context, uri: Uri): Result<Unit> = runCatching {
        val src = ctx.contentResolver.openInputStream(uri)!!.use { BitmapFactory.decodeStream(it) } ?: error("Not a picture Android can read (PNG, JPG or WebP)")
        val s = 512f / maxOf(src.width, src.height)
        val b = if (s < 1f) Bitmap.createScaledBitmap(src, (src.width * s).toInt(), (src.height * s).toInt(), true) else src
        file(ctx).outputStream().use { b.compress(Bitmap.CompressFormat.PNG, 100, it) }
        bitmap = b
        bump(ctx)
    }

    fun reset(ctx: Context) {
        file(ctx).delete()
        bitmap = null
        bump(ctx)
    }

    fun setSize(ctx: Context, dp: Int) { save(ctx) { putInt("size", dp) }; look.value = look.value.copy(sizeDp = dp) }
    fun setTint(ctx: Context, t: Tint) { save(ctx) { putString("tint", t.name) }; look.value = look.value.copy(tint = t) }
    private fun bump(ctx: Context) { look.value = look.value.copy(version = look.value.version + 1) }
    private fun save(ctx: Context, f: android.content.SharedPreferences.Editor.() -> Unit) =
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().apply(f).apply()

    /** Android can't swap an app's own launcher icon, so this pins a home-screen shortcut with the custom picture. */
    fun pinShortcut(ctx: Context) {
        val sm = ctx.getSystemService(ShortcutManager::class.java)
        if (sm?.isRequestPinShortcutSupported != true) {
            Toast.makeText(ctx, "This launcher doesn't allow shortcuts", Toast.LENGTH_SHORT).show(); return
        }
        val icon = bitmap?.let { Icon.createWithAdaptiveBitmap(padded(it)) } ?: Icon.createWithResource(ctx, R.mipmap.ic_launcher)
        val info = ShortcutInfo.Builder(ctx, "custom-icon-${System.currentTimeMillis()}")
            .setShortLabel("HeadsetBridge")
            .setIcon(icon)
            .setIntent(Intent(ctx, MainActivity::class.java).setAction(Intent.ACTION_MAIN))
            .build()
        sm.requestPinShortcut(info, null)
    }

    /** Adaptive icons crop the outer third; centre the picture in the safe zone. */
    private fun padded(b: Bitmap): Bitmap {
        val n = 432
        val out = Bitmap.createBitmap(n, n, Bitmap.Config.ARGB_8888)
        val c = android.graphics.Canvas(out)
        val inner = 264f
        val s = inner / maxOf(b.width, b.height)
        val w = b.width * s; val h = b.height * s
        c.drawBitmap(b, null, android.graphics.RectF((n - w) / 2, (n - h) / 2, (n + w) / 2, (n + h) / 2), android.graphics.Paint(android.graphics.Paint.FILTER_BITMAP_FLAG))
        return out
    }
}

/** The header icon, as the user set it. */
@Composable
internal fun HeaderIcon(sizeDp: Int? = null) {
    val look by AppIcon.look.collectAsState()
    val size = (sizeDp ?: look.sizeDp).dp
    val filter = when (look.tint) {
        AppIcon.Tint.Original -> null
        AppIcon.Tint.Accent -> ColorFilter.tint(Hb.Accent1)
        AppIcon.Tint.White -> ColorFilter.tint(Color.White)
        AppIcon.Tint.Mono -> ColorFilter.colorMatrix(androidx.compose.ui.graphics.ColorMatrix().apply { setToSaturation(0f) })
    }
    val custom = remember(look.version) { AppIcon.custom() }
    if (custom != null) Image(custom.asImageBitmap(), null, Modifier.size(size).clip(RoundedCornerShape(size / 4)), colorFilter = filter)
    else Image(painterResource(R.drawable.app_logo), null, Modifier.size(size), colorFilter = filter)
}

@Composable
private fun <T> remember(key: Any?, calc: () -> T): T = androidx.compose.runtime.remember(key, calc)

/** Appearance → App icon: pick a picture, size, colour, live preview, home-screen shortcut. */
@Composable
internal fun AppIconSection() {
    val ctx = LocalContext.current
    val look by AppIcon.look.collectAsState()
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) AppIcon.setImage(ctx, uri).onFailure { Toast.makeText(ctx, it.message, Toast.LENGTH_LONG).show() }
    }
    Section("App icon") {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(
                Modifier.size(88.dp).clip(RoundedCornerShape(Hb.radius * 2)).background(Hb.SurfaceHi).border(1.dp, Hb.Outline, RoundedCornerShape(Hb.radius * 2)),
                contentAlignment = Alignment.Center,
            ) { HeaderIcon(56) }
            Spacer(Modifier.width(16.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                HeaderIcon()
                Spacer(Modifier.width(8.dp))
                Text("HeadsetBridge", style = MaterialTheme.typography.titleMedium)
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onClick = { pick.launch(arrayOf("image/png", "image/jpeg", "image/webp")) }, Modifier.weight(1f)) { Text("Choose…", maxLines = 1) }
            OutlinedButton(onClick = { AppIcon.reset(ctx) }, Modifier.weight(1f)) { Text("Default", maxLines = 1) }
        }
        Text("Size  ${look.sizeDp} dp", style = MaterialTheme.typography.bodyMedium)
        Slider(look.sizeDp.toFloat(), { AppIcon.setSize(ctx, it.toInt()) }, valueRange = 20f..48f, steps = 6)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            AppIcon.Tint.entries.forEach { t ->
                val on = look.tint == t
                Box(
                    Modifier.weight(1f).clip(CircleShape).background(if (on) Hb.Accent1 else Hb.SurfaceHi).clickable { AppIcon.setTint(ctx, t) }
                        .border(1.dp, Hb.Outline, CircleShape),
                    contentAlignment = Alignment.Center,
                ) { Text(t.label, color = if (on) Hb.OnAccent else Hb.Text, maxLines = 1, modifier = Modifier.padding(vertical = 8.dp)) }
            }
        }
        OutlinedButton(onClick = { AppIcon.pinShortcut(ctx) }, Modifier.fillMaxWidth()) { Text("Add to home screen with this icon", maxLines = 1) }
        Text("Android doesn't let apps change their own launcher icon; the shortcut uses your picture. SVG: export it as PNG first.", style = MaterialTheme.typography.bodySmall, color = Hb.Muted)
    }
}

