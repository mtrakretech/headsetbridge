package app.headsetbridge.core

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** The user's own names for PCs, and PCs they hid from the list. Keyed by PC fingerprint (stays the same when the PC is renamed or moves). */
data class PcLabelState(val names: Map<String, String> = emptyMap(), val hidden: Set<String> = emptySet()) {
    fun nameFor(fp: String?, fallback: String): String = fp?.let { names[it] }?.takeIf { it.isNotBlank() } ?: fallback
}

class PcLabels(context: Context) {
    private val prefs = context.getSharedPreferences("pc_labels", Context.MODE_PRIVATE)
    private val _state = MutableStateFlow(read())
    val state: StateFlow<PcLabelState> = _state

    private fun read(): PcLabelState {
        val names = prefs.all.filterKeys { it.startsWith(NAME) }
            .mapNotNull { (k, v) -> (v as? String)?.let { k.removePrefix(NAME) to it } }.toMap()
        return PcLabelState(names, prefs.getStringSet(HIDDEN, emptySet())!!.toSet())
    }

    /** Blank resets to the PC's own name. */
    fun rename(fp: String, name: String) {
        val n = name.trim().take(40)
        prefs.edit().apply { if (n.isEmpty()) remove(NAME + fp) else putString(NAME + fp, n) }.apply()
        _state.value = read()
    }

    fun setHidden(fp: String, hidden: Boolean) {
        val set = _state.value.hidden.toMutableSet().apply { if (hidden) add(fp) else remove(fp) }
        prefs.edit().putStringSet(HIDDEN, set).apply()
        _state.value = read()
    }

    private companion object {
        const val NAME = "name:"
        const val HIDDEN = "hidden"
    }
}
