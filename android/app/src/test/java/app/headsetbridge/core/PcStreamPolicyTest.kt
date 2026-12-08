package app.headsetbridge.core

import org.junit.Assert.assertEquals
import org.junit.Test

class PcStreamPolicyTest {
    @Test fun wantedStreamPlays() =
        assertEquals(PcStreamPolicy.Play, PcStreamPolicy.onStart(want = true, msSinceToggle = 10))

    @Test fun startRightAfterTurningOffIsRefused() =
        assertEquals(PcStreamPolicy.Refuse, PcStreamPolicy.onStart(want = false, msSinceToggle = 500))

    @Test fun pcStartedLongAfterIsAccepted() =
        assertEquals(PcStreamPolicy.AcceptFromPc, PcStreamPolicy.onStart(want = false, msSinceToggle = 10_000))
}
