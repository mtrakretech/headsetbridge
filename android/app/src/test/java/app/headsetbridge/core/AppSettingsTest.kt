package app.headsetbridge.core

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import uniffi.hb_core_ffi.LatencyMode

@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class)
class AppSettingsTest {
    private val ctx: Context = ApplicationProvider.getApplicationContext()

    @Test
    fun defaults() {
        val s = AppSettings(ctx)
        assertTrue(s.privacyMode.value)
        assertTrue(s.pauseWhenPcPlays.value)
        assertTrue(s.autoConnect.value)
        assertEquals(1.0f, s.remoteVolume.value)
        assertFalse(s.remoteMuted.value)
        assertEquals(LatencyMode.BALANCED, s.latencyMode.value)
    }

    @Test
    fun valuesSurviveRecreate() {
        AppSettings(ctx).apply {
            setPrivacyMode(false)
            setRemoteVolume(0.3f)
            setRemoteMuted(true)
            setLatencyMode(LatencyMode.LOW)
        }
        val s = AppSettings(ctx)
        assertFalse(s.privacyMode.value)
        assertEquals(0.3f, s.remoteVolume.value)
        assertTrue(s.remoteMuted.value)
        assertEquals(LatencyMode.LOW, s.latencyMode.value)
    }

    @Test
    fun phase3Defaults() {
        val s = AppSettings(ctx)
        assertTrue(s.forwardNotifications.value)
        assertTrue("notification sounds play on the PC by default (owner asked)", s.silenceAll.value)
        assertFalse(s.pcAudio.value)
        assertEquals(Look.default, s.look.value)
    }

    @Test
    fun lookIsRemembered() {
        val custom = Look.default.copy(preset = "Custom", accent = 0x80FF0000L, radius = 4)
        AppSettings(ctx).setLook(custom)
        assertEquals(custom, AppSettings(ctx).look.value)
    }
}
