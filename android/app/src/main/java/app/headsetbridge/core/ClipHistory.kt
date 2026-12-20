package app.headsetbridge.core

import android.content.Context
import android.content.SharedPreferences
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import org.json.JSONArray
import org.json.JSONObject

/** One clipboard entry kept by the clipboard manager. */
data class Clip(val id: Long, val text: String, val time: Long, val fromPc: Boolean, val pinned: Boolean)

/** Clipboard history synced with the PC: pin, re-copy, delete, clear. Kept on this phone only. */
object ClipHistory {
    private const val KEY = "clip_history"
    private const val MAX = 200
    private var prefs: SharedPreferences? = null
    private val _items = MutableStateFlow<List<Clip>>(emptyList())
    val items: StateFlow<List<Clip>> = _items

    fun init(ctx: Context) {
        if (prefs != null) return
        prefs = ctx.getSharedPreferences("clipboard", Context.MODE_PRIVATE)
        _items.value = load(prefs?.getString(KEY, null))
    }

    @Synchronized
    fun add(text: String, fromPc: Boolean, now: Long = System.currentTimeMillis()) {
        if (text.isBlank()) return
        val old = _items.value.firstOrNull { it.text == text }
        val rest = _items.value.filter { it.text != text }
        val entry = Clip(old?.id ?: now, text, now, fromPc, old?.pinned ?: false)
        set(trim(listOf(entry) + rest))
    }

    @Synchronized fun togglePin(id: Long) = set(_items.value.map { if (it.id == id) it.copy(pinned = !it.pinned) else it })
    @Synchronized fun remove(id: Long) = set(_items.value.filter { it.id != id })
    /** Clears everything except pinned entries. */
    @Synchronized fun clearUnpinned() = set(_items.value.filter { it.pinned })
    @Synchronized fun clearAll() = set(emptyList())

    /** Pinned first, then newest first. */
    fun sorted(list: List<Clip>) = list.sortedWith(compareByDescending<Clip> { it.pinned }.thenByDescending { it.time })

    internal fun trim(list: List<Clip>): List<Clip> {
        val pinned = list.filter { it.pinned }
        val loose = list.filter { !it.pinned }.take((MAX - pinned.size).coerceAtLeast(0))
        return list.filter { it.pinned || it in loose }
    }

    private fun set(list: List<Clip>) {
        _items.value = list
        prefs?.edit()?.putString(KEY, save(list))?.apply()
    }

    internal fun save(list: List<Clip>): String = JSONArray().apply {
        list.forEach { put(JSONObject().put("id", it.id).put("t", it.text).put("at", it.time).put("pc", it.fromPc).put("pin", it.pinned)) }
    }.toString()

    internal fun load(s: String?): List<Clip> = runCatching {
        val a = JSONArray(s ?: return emptyList())
        (0 until a.length()).map { i ->
            val o = a.getJSONObject(i)
            Clip(o.getLong("id"), o.getString("t"), o.getLong("at"), o.optBoolean("pc"), o.optBoolean("pin"))
        }
    }.getOrDefault(emptyList())
}
