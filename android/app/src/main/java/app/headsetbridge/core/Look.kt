package app.headsetbridge.core

import org.json.JSONObject
import kotlin.math.pow

/**
 * Everything the user can change about the look; the same model and presets as the PC app.
 * Colors are stored as ARGB longs; shown and typed as #RRGGBBAA like on the PC.
 */
data class Look(
    val preset: String,
    val accent: Long,
    val accent2: Long,
    val background: Long,
    val surface: Long,
    val text: Long,
    /** Corner roundness, 0..24 dp. */
    val radius: Int = 12,
    /** Accent → second accent gradients on the big button and logo. */
    val gradients: Boolean = true,
) {
    val isLight: Boolean get() = luminance(background) > 0.5

    fun toJson(): String = JSONObject()
        .put("preset", preset).put("accent", accent).put("accent2", accent2).put("background", background)
        .put("surface", surface).put("text", text).put("radius", radius).put("gradients", gradients)
        .toString()

    companion object {
        private fun rgba(x: Long): Long = ((x and 0xFF) shl 24) or (x ushr 8) // RRGGBBAA → AARRGGBB

        private fun of(name: String, bg: Long, sf: Long, tx: Long, a: Long, a2: Long) = Look(
            name, rgba(a), rgba(a2), rgba(bg), rgba(sf), rgba(tx),
            gradients = name != "Black" && name != "Paper",
        )

        val presets = listOf(
            of("Midnight", 0x0E1015FF, 0x171A21FF, 0xE8EAF0FF, 0x7C8CFFFF, 0x38BDF8FF),
            of("Graphite", 0x121212FF, 0x1C1C1EFF, 0xF2F2F7FF, 0x0A84FFFF, 0x64D2FFFF),
            of("Aurora", 0x0B1215FF, 0x132027FF, 0xE6F1F2FF, 0x2DD4BFFF, 0xA3E635FF),
            of("Ember", 0x140F0DFF, 0x1F1815FF, 0xF5EDE8FF, 0xFF7A45FF, 0xFFC53DFF),
            of("Orchid", 0x120E17FF, 0x1C1624FF, 0xEFE8F6FF, 0xC084FCFF, 0xF472B6FF),
            of("Black", 0x000000FF, 0x101012FF, 0xFFFFFFFF, 0xF4F4F5FF, 0xA1A1AAFF),
            of("Paper", 0xF4F5F7FF, 0xFFFFFFFF, 0x15171CFF, 0x3B5BDBFF, 0x0CA678FF),
            of("Glass", 0x0E1015D0, 0xFFFFFF14, 0xF2F4F8FF, 0x7DD3FCFF, 0xC4B5FDFF),
        )

        val default: Look = presets.first()

        fun preset(name: String): Look? = presets.firstOrNull { it.preset == name }

        /** "#RRGGBB" or "#RRGGBBAA" → ARGB. */
        fun parseHex(s: String): Long? {
            val h = s.trim().removePrefix("#")
            val v = h.toLongOrNull(16) ?: return null
            return when (h.length) {
                6 -> 0xFF000000L or v
                8 -> rgba(v)
                else -> null
            }
        }

        fun toHex(argb: Long): String {
            val a = (argb ushr 24) and 0xFF
            val rgb = argb and 0xFFFFFF
            return if (a == 0xFFL) "#%06X".format(rgb) else "#%06X%02X".format(rgb, a)
        }

        fun luminance(argb: Long): Double {
            fun ch(shift: Int): Double {
                val v = ((argb ushr shift) and 0xFF) / 255.0
                return if (v <= 0.04045) v / 12.92 else ((v + 0.055) / 1.055).pow(2.4)
            }
            return 0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
        }

        fun fromJson(s: String?): Look = runCatching {
            val o = JSONObject(s!!)
            Look(
                o.getString("preset"), o.getLong("accent"), o.getLong("accent2"), o.getLong("background"),
                o.getLong("surface"), o.getLong("text"), o.optInt("radius", 12).coerceIn(0, 24), o.optBoolean("gradients", true),
            )
        }.getOrDefault(default)
    }
}
