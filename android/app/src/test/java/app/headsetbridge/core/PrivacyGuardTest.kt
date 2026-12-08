package app.headsetbridge.core

import android.content.Context
import android.media.AudioManager
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class)
class PrivacyGuardTest {
    private val ctx: Context = ApplicationProvider.getApplicationContext()
    private val am = ctx.getSystemService(AudioManager::class.java)

    @Test
    fun engageSilencesAndReleaseRestores() {
        am.setStreamVolume(AudioManager.STREAM_MUSIC, 9, 0)
        val g = PrivacyGuard(ctx)
        g.engage()
        assertEquals(0, am.getStreamVolume(AudioManager.STREAM_MUSIC))
        g.release()
        assertEquals(9, am.getStreamVolume(AudioManager.STREAM_MUSIC))
    }

    @Test
    fun recoversVolumeAfterAppDiedWhileEngaged() {
        am.setStreamVolume(AudioManager.STREAM_MUSIC, 7, 0)
        PrivacyGuard(ctx).engage()
        // Process dies: a fresh guard finds the saved volume and puts it back.
        PrivacyGuard(ctx).recoverIfStale()
        assertEquals(7, am.getStreamVolume(AudioManager.STREAM_MUSIC))
    }

    @Test
    fun releaseWithoutEngageChangesNothing() {
        am.setStreamVolume(AudioManager.STREAM_MUSIC, 5, 0)
        PrivacyGuard(ctx).release()
        assertEquals(5, am.getStreamVolume(AudioManager.STREAM_MUSIC))
    }

    @Test
    fun silenceAllParksAndRestoresEveryStream() {
        am.setStreamVolume(AudioManager.STREAM_MUSIC, 9, 0)
        am.setStreamVolume(AudioManager.STREAM_NOTIFICATION, 5, 0)
        am.setStreamVolume(AudioManager.STREAM_RING, 6, 0)
        am.setStreamVolume(AudioManager.STREAM_SYSTEM, 4, 0)
        val g = PrivacyGuard(ctx)
        g.engage(silenceAll = true)
        for (s in listOf(AudioManager.STREAM_MUSIC, AudioManager.STREAM_NOTIFICATION, AudioManager.STREAM_RING, AudioManager.STREAM_SYSTEM)) {
            assertEquals("stream $s silenced", 0, am.getStreamVolume(s))
        }
        g.release()
        assertEquals(9, am.getStreamVolume(AudioManager.STREAM_MUSIC))
        assertEquals(5, am.getStreamVolume(AudioManager.STREAM_NOTIFICATION))
        assertEquals(6, am.getStreamVolume(AudioManager.STREAM_RING))
        assertEquals(4, am.getStreamVolume(AudioManager.STREAM_SYSTEM))
    }

    @Test
    fun alarmNeverTouched() {
        am.setStreamVolume(AudioManager.STREAM_ALARM, 6, 0)
        PrivacyGuard(ctx).engage(silenceAll = true)
        assertEquals(6, am.getStreamVolume(AudioManager.STREAM_ALARM))
    }

    @Test
    fun mediaOnlyLeavesRingAlone() {
        am.setStreamVolume(AudioManager.STREAM_RING, 6, 0)
        PrivacyGuard(ctx).engage(silenceAll = false)
        assertEquals(6, am.getStreamVolume(AudioManager.STREAM_RING))
    }

    @Test
    fun widenWhileEngagedKeepsFirstSavedVolume() {
        am.setStreamVolume(AudioManager.STREAM_MUSIC, 8, 0)
        am.setStreamVolume(AudioManager.STREAM_RING, 3, 0)
        val g = PrivacyGuard(ctx)
        g.engage(silenceAll = false)
        g.engage(silenceAll = true)
        g.release()
        assertEquals(8, am.getStreamVolume(AudioManager.STREAM_MUSIC))
        assertEquals(3, am.getStreamVolume(AudioManager.STREAM_RING))
    }

    @Test
    fun applyReportsNothingStuckWhenEverythingWentQuiet() {
        am.setStreamVolume(AudioManager.STREAM_RING, 6, 0)
        val stuck = PrivacyGuard(ctx).apply(music = true, others = true)
        assertEquals(emptyList<Int>(), stuck)
        assertEquals(0, am.getStreamVolume(AudioManager.STREAM_RING))
    }
}
