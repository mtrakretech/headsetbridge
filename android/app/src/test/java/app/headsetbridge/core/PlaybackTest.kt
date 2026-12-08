package app.headsetbridge.core

import org.junit.Assert.assertEquals
import org.junit.Test

class PlaybackTest {
    @Test fun formatsTimes() {
        assertEquals("0:00", Playback.fmt(0))
        assertEquals("1:01", Playback.fmt(61_000))
        assertEquals("1:02:03", Playback.fmt(3_723_000))
    }

    @Test fun positionMovesOnWhilePlayingAndStopsAtTheEnd() {
        val p = Playback(positionMs = 10_000, lengthMs = 20_000, atMs = 1_000, playing = true)
        assertEquals(15_000, p.positionAt(6_000))
        assertEquals(20_000, p.positionAt(60_000))
        assertEquals(10_000, p.copy(playing = false).positionAt(6_000))
    }
}
