package app.headsetbridge.core

/** The PC player's position as last reported, moved on locally while it plays. */
data class Playback(val positionMs: Long, val lengthMs: Long, val atMs: Long, val playing: Boolean) {
    fun positionAt(nowMs: Long): Long {
        val p = if (playing) positionMs + (nowMs - atMs) else positionMs
        return if (lengthMs > 0) p.coerceIn(0, lengthMs) else p.coerceAtLeast(0)
    }

    companion object {
        fun fmt(ms: Long): String {
            val t = ms / 1000
            val h = t / 3600
            val m = (t % 3600) / 60
            val s = t % 60
            return if (h > 0) "%d:%02d:%02d".format(h, m, s) else "%d:%02d".format(m, s)
        }
    }
}
