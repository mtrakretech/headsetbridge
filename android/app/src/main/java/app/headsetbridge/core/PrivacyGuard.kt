package app.headsetbridge.core

import android.content.Context
import android.media.AudioManager

/**
 * Privacy mode: silences the phone's media output while streaming. Playback capture taps
 * the mix before the device volume, so the PC still gets full-level audio.
 * The previous volume is persisted, so it comes back even if the app is killed mid-stream.
 */
class PrivacyGuard(context: Context) {
    private val am = context.getSystemService(AudioManager::class.java)
    private val prefs = context.getSharedPreferences("privacy_guard", Context.MODE_PRIVATE)

    fun engage() {
        if (!prefs.contains(SAVED)) {
            prefs.edit().putInt(SAVED, am.getStreamVolume(AudioManager.STREAM_MUSIC)).commit()
        }
        am.setStreamVolume(AudioManager.STREAM_MUSIC, 0, 0)
    }

    fun release() {
        if (!prefs.contains(SAVED)) return
        val saved = prefs.getInt(SAVED, 0)
        // Only restore if the user didn't turn the volume up themselves meanwhile.
        if (am.getStreamVolume(AudioManager.STREAM_MUSIC) == 0) {
            am.setStreamVolume(AudioManager.STREAM_MUSIC, saved, 0)
        }
        prefs.edit().remove(SAVED).commit()
    }

    /** Call at app start: a volume saved by a previous process that died while engaged. */
    fun recoverIfStale() = release()

    val engaged: Boolean get() = prefs.contains(SAVED)

    private companion object {
        const val SAVED = "saved_music_volume"
    }
}
