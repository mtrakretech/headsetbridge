package app.headsetbridge.core

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.SharedPreferences
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.core.content.FileProvider
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest

/** One clipboard entry: text, or an image kept in the app's files (path in [image]). */
data class Clip(
    val id: Long,
    val text: String,
    val time: Long,
    val fromPc: Boolean,
    val pinned: Boolean,
    val image: String? = null,
) {
    val isImage get() = image != null
    val link: String? get() = if (isImage) null else ClipHistory.firstLink(text)
}

/** Clipboard history synced with the PC: pin, re-copy, edit, delete, clear. Kept on this phone only. */
object ClipHistory {
    /** File names with this prefix are clipboard images, not downloads. Same on the PC. */
    const val IMAGE_PREFIX = "hb-clip-"
    private const val KEY = "clip_history"
    private const val MAX = 200
    private var prefs: SharedPreferences? = null
    private lateinit var dir: File
    private val _items = MutableStateFlow<List<Clip>>(emptyList())
    val items: StateFlow<List<Clip>> = _items

    fun init(ctx: Context) {
        if (prefs != null) return
        dir = File(ctx.filesDir, "clips").apply { mkdirs() }
        prefs = ctx.getSharedPreferences("clipboard", Context.MODE_PRIVATE)
        _items.value = load(prefs?.getString(KEY, null)).filter { it.image == null || File(it.image).exists() }
    }

    @Synchronized
    fun add(text: String, fromPc: Boolean, now: Long = System.currentTimeMillis()) {
        if (text.isBlank()) return
        val old = _items.value.firstOrNull { it.image == null && it.text == text }
        val rest = _items.value.filter { it !== old }
        set(trim(listOf(Clip(old?.id ?: now, text, now, old?.fromPc ?: fromPc, old?.pinned ?: false)) + rest))
    }

    /** Takes ownership of [file] (moved into the history folder); returns the stored entry. */
    @Synchronized
    fun addImage(file: File, fromPc: Boolean, now: Long = System.currentTimeMillis()): Clip {
        val hash = digest(file)
        _items.value.firstOrNull { it.image != null && File(it.image).name.startsWith(hash) }?.let { old ->
            file.delete()
            val moved = old.copy(time = now, fromPc = fromPc)
            set(listOf(moved) + _items.value.filter { it.id != old.id })
            return moved
        }
        val dest = File(dir, "$hash.png")
        if (!file.renameTo(dest)) { file.copyTo(dest, true); file.delete() }
        val c = Clip(now, "", now, fromPc, false, dest.path)
        set(trim(listOf(c) + _items.value))
        return c
    }

    @Synchronized fun togglePin(id: Long) = set(_items.value.map { if (it.id == id) it.copy(pinned = !it.pinned) else it })
    @Synchronized fun edit(id: Long, text: String) = set(_items.value.map { if (it.id == id) it.copy(text = text) else it })
    @Synchronized fun remove(id: Long) {
        _items.value.firstOrNull { it.id == id }?.image?.let { File(it).delete() }
        set(_items.value.filter { it.id != id })
    }
    @Synchronized fun restore(c: Clip) { if (_items.value.none { it.id == c.id }) set(listOf(c) + _items.value) }
    /** Clears everything except pinned entries. */
    @Synchronized fun clearUnpinned() {
        _items.value.filter { !it.pinned }.forEach { c -> c.image?.let { File(it).delete() } }
        set(_items.value.filter { it.pinned })
    }

    /** Replaces an image entry's picture (after an edit). */
    @Synchronized fun replaceImage(id: Long, bmp: Bitmap) {
        val c = _items.value.firstOrNull { it.id == id } ?: return
        val f = File(c.image ?: return)
        f.outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        set(_items.value.map { if (it.id == id) it.copy(time = it.time) else it })
        version.value++
    }
    /** Bumped when an image's pixels change, so previews reload. */
    val version = MutableStateFlow(0)

    /** Pinned first, then newest first. */
    fun sorted(list: List<Clip>) = list.sortedWith(compareByDescending<Clip> { it.pinned }.thenByDescending { it.time })

    /** Puts an entry on the phone's clipboard. */
    fun copy(ctx: Context, c: Clip) {
        val cm = ctx.getSystemService(ClipboardManager::class.java)
        if (c.image != null) {
            val uri = uriFor(ctx, c)
            cm.setPrimaryClip(ClipData.newUri(ctx.contentResolver, "Image", uri))
        } else {
            cm.setPrimaryClip(ClipData.newPlainText("HeadsetBridge", c.text))
        }
    }

    fun uriFor(ctx: Context, c: Clip): Uri = FileProvider.getUriForFile(ctx, ctx.packageName + ".files", File(c.image!!))

    /** Sends an entry to the PC's clipboard. */
    fun sendToPc(c: Clip) {
        if (c.image == null) { CoreBridge.sendClipText(c.text); return }
        val tmp = File(dir.parentFile, "clip-out-${System.nanoTime()}.png")
        File(c.image).copyTo(tmp, true)
        CoreBridge.sendFile(tmp.path, IMAGE_PREFIX + System.currentTimeMillis() + ".png")
    }

    fun firstLink(text: String): String? =
        Regex("""https?://[^\s<>"']+""").find(text)?.value?.trimEnd('.', ',', ')', ']')

    internal fun trim(list: List<Clip>): List<Clip> {
        val pinned = list.filter { it.pinned }
        val loose = list.filter { !it.pinned }.take((MAX - pinned.size).coerceAtLeast(0)).toSet()
        list.filter { !it.pinned && it !in loose }.forEach { c -> c.image?.let { File(it).delete() } }
        return list.filter { it.pinned || it in loose }
    }

    private fun digest(f: File): String {
        val md = MessageDigest.getInstance("SHA-256")
        f.inputStream().use { inp -> val b = ByteArray(65536); while (true) { val n = inp.read(b); if (n < 0) break; md.update(b, 0, n) } }
        return md.digest().take(12).joinToString("") { "%02x".format(it) }
    }

    fun decode(path: String, max: Int = 1600): Bitmap? = runCatching {
        val o = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(path, o)
        var s = 1
        while (o.outWidth / (s * 2) >= max || o.outHeight / (s * 2) >= max) s *= 2
        BitmapFactory.decodeFile(path, BitmapFactory.Options().apply { inSampleSize = s })
    }.getOrNull()

    private fun set(list: List<Clip>) {
        _items.value = list
        prefs?.edit()?.putString(KEY, save(list))?.apply()
    }

    internal fun save(list: List<Clip>): String = JSONArray().apply {
        list.forEach {
            put(JSONObject().put("id", it.id).put("t", it.text).put("at", it.time).put("pc", it.fromPc).put("pin", it.pinned).apply { it.image?.let { p -> put("img", p) } })
        }
    }.toString()

    internal fun load(s: String?): List<Clip> = runCatching {
        val a = JSONArray(s ?: return emptyList())
        (0 until a.length()).map { i ->
            val o = a.getJSONObject(i)
            Clip(o.getLong("id"), o.getString("t"), o.getLong("at"), o.optBoolean("pc"), o.optBoolean("pin"), if (o.has("img")) o.getString("img") else null)
        }
    }.getOrDefault(emptyList())
}
