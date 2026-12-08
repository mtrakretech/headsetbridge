package app.headsetbridge.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class)
class LookTest {
    @Test fun hexIsRrggbbaaLikeThePcApp() {
        assertEquals(0xFF7C8CFFL, Look.parseHex("#7C8CFF"))
        assertEquals(0x14FFFFFFL, Look.parseHex("ffffff14"))
        assertNull(Look.parseHex("#12345"))
        assertNull(Look.parseHex("#GGGGGG"))
        assertEquals("#7C8CFF", Look.toHex(0xFF7C8CFFL))
        assertEquals("#FFFFFF14", Look.toHex(0x14FFFFFFL))
    }

    @Test fun presetsMatchThePcAndHaveReadableText() {
        assertEquals(listOf("Midnight", "Graphite", "Aurora", "Ember", "Orchid", "Black", "Paper", "Glass"), Look.presets.map { it.preset })
        for (l in Look.presets) {
            val (a, b) = Look.luminance(l.text) to Look.luminance(l.background)
            val contrast = (maxOf(a, b) + 0.05) / (minOf(a, b) + 0.05)
            assertTrue("${l.preset}: $contrast", contrast >= 7.0)
        }
        assertEquals(0xFF7C8CFFL, Look.preset("Midnight")!!.accent)
    }

    @Test fun survivesSaving() {
        val l = Look.preset("Glass")!!.copy(radius = 20, gradients = false)
        assertEquals(l, Look.fromJson(l.toJson()))
        assertEquals(Look.default, Look.fromJson("{broken"))
    }

    @Test fun lightThemesAreDetected() {
        assertTrue(Look.preset("Paper")!!.isLight)
        assertTrue(!Look.preset("Midnight")!!.isLight)
    }
}
