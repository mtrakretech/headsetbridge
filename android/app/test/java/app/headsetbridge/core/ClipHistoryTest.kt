package app.headsetbridge.core

import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class ClipHistoryTest {
    @Test fun saveLoadAndOrder() {
        val a = Clip(1, "a", 10, false, false)
        val b = Clip(2, "b", 5, true, true)
        val back = ClipHistory.load(ClipHistory.save(listOf(a, b)))
        assertEquals(listOf(a, b), back)
        assertEquals(listOf(b, a), ClipHistory.sorted(back))
    }
}
