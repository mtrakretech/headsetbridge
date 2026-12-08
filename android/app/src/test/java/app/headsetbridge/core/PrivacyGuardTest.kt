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
}
