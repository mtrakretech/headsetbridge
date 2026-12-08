package app.headsetbridge.core

import android.content.Context
import android.media.AudioManager

/**
 * Keeps the phone silent while its sound goes to the PC. Playback capture taps the mix
 * before the device volume, so the PC still gets full-level media audio.
 *
 * - media: STREAM_MUSIC.
 * - everything else (optional): notifications, ringtone and system sounds. Those can't be
 *   captured; the PC plays its own chime/ring for them instead.
 * Alarms and calls in progress are never touched. Saved volumes are persisted, so they come
 * back even if the app is killed while engaged.
 */
class PrivacyGuard(context: Context) {
    private val am = context.getSystemService(AudioManager::class.java)
    private val prefs = context.getSharedPreferences("privacy_guard", Context.MODE_PRIVATE)

    /** Silences media, plus notifications/ring/system when [silenceAll]. */
    fun engage(silenceAll: Boolean = false): List<Int> = apply(music = true, others = silenceAll)

    /**
     * Sets exactly which groups are silenced; anything else is restored. Returns the streams
     * that should be silent but are not (the phone refused, usually for want of Do Not
     * Disturb access), so the app can say what is missing.
     */
    fun apply(music: Boolean, others: Boolean): List<Int> {
        for (s in OTHERS) if (others) park(s) else restore(s)
        if (music) park(AudioManager.STREAM_MUSIC) else restore(AudioManager.STREAM_MUSIC)
        val wanted = (if (others) OTHERS else emptyList()) + (if (music) listOf(AudioManager.STREAM_MUSIC) else emptyList())
        return wanted.filter { am.getStreamVolume(it) > 0 }
    }

    fun release() {
        apply(music = false, others = false)
    }

    /** Call at app start: volumes saved by a previous process that died while engaged. */
    fun recoverIfStale() = release()

    val engaged: Boolean get() = ALL.any { prefs.contains(key(it)) }

    private fun park(stream: Int) {
        val k = key(stream)
        val before = am.getStreamVolume(stream)
        if (!prefs.contains(k)) prefs.edit().putInt(k, before).commit()
        // Ring/notification at 0 can need Do Not Disturb access on some phones: fail soft.
        if (runCatching { am.setStreamVolume(stream, 0, 0) }.isFailure && before != 0) {
            prefs.edit().remove(k).commit()
        }
    }

    private fun restore(stream: Int) {
        val k = key(stream)
        if (!prefs.contains(k)) return
        val saved = prefs.getInt(k, 0)
        // Only restore if the user didn't turn the volume up themselves meanwhile.
        if (am.getStreamVolume(stream) == 0) runCatching { am.setStreamVolume(stream, saved, 0) }
        prefs.edit().remove(k).commit()
    }

    private companion object {
        val OTHERS = listOf(AudioManager.STREAM_NOTIFICATION, AudioManager.STREAM_RING, AudioManager.STREAM_SYSTEM)
        val ALL = OTHERS + AudioManager.STREAM_MUSIC

        // The music key predates the other streams; keep its name so old saves still restore.
        fun key(stream: Int) = if (stream == AudioManager.STREAM_MUSIC) "saved_music_volume" else "saved_stream_$stream"
    }
}
