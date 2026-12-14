package app.headsetbridge.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class)
class UpdaterTest {
    private val json = """{"tag_name":"v0.3.1","body":"Faster pairing","assets":[
        {"name":"HeadsetBridge-0.3.1.apk","browser_download_url":"https://github.com/o/r/releases/download/v0.3.1/HeadsetBridge-0.3.1.apk"},
        {"name":"SHA256SUMS","browser_download_url":"https://github.com/o/r/releases/download/v0.3.1/SHA256SUMS"}]}"""

    @Test fun versionsCompareNumerically() {
        assertTrue(Updater.isNewer("v0.10.0", "0.9.9"))
        assertFalse(Updater.isNewer("v0.1.0", "0.1.0"))
        assertFalse(Updater.isNewer("junk", "0.1.0"))
    }

    @Test fun releaseGivesApkAndChecksums() {
        val r = Updater.parseRelease(json)!!
        assertEquals("0.3.1", r.version)
        assertEquals("HeadsetBridge-0.3.1.apk", r.apkName)
        assertTrue(r.sumsUrl.endsWith("/SHA256SUMS"))
    }

    @Test fun checksumByName() {
        val sums = "ABC  HeadsetBridge-0.3.1.apk\ndef *hb-desktop-linux-x86_64\n"
        assertEquals("abc", Updater.sumFor(sums, "HeadsetBridge-0.3.1.apk"))
        assertNull(Updater.sumFor(sums, "nope"))
    }

    @Test fun onlyGithubIsTrusted() {
        assertTrue(Updater.trusted("https://github.com/o/r/x"))
        assertTrue(Updater.trusted("https://objects.githubusercontent.com/x"))
        assertFalse(Updater.trusted("https://github.com.evil.io/x"))
        assertFalse(Updater.trusted("http://github.com/x"))
    }

    @Test
    fun checksAtStartThenEverySixHours() {
        val now = 1_000_000_000L
        assertTrue(Updater.shouldCheck(true, true, null, now))
        assertFalse(Updater.shouldCheck(false, true, null, now))
        assertFalse(Updater.shouldCheck(true, false, null, now))
        assertFalse(Updater.shouldCheck(true, true, now, now + 1000))
        assertTrue(Updater.shouldCheck(true, true, now, now + Updater.CHECK_EVERY_MS))
    }

    @Test
    fun busyOrReadyStatesBlockNewChecks() {
        assertTrue(Updater.idle(Updater.State.UpToDate))
        assertFalse(Updater.idle(Updater.State.Checking))
        assertFalse(Updater.idle(Updater.State.Downloading("0.3.1")))
    }

    @Test
    fun picksNewestReleaseThatHasAnApk() {
        fun rel(tag: String, apk: Boolean) = """{"tag_name":"$tag","draft":false,"prerelease":false,"body":"","assets":[""" +
            (if (apk) """{"name":"HeadsetBridge.apk","browser_download_url":"https://github.com/x/a.apk"},""" else "") +
            """{"name":"SHA256SUMS","browser_download_url":"https://github.com/x/SHA256SUMS"}]}"""
        val r = Updater.pickRelease("[${rel("v0.3.9", false)},${rel("v0.3.8", true)},${rel("v0.3.7", true)}]")
        assertEquals("0.3.8", r!!.version)
        assertEquals(null, Updater.pickRelease("[${rel("v0.3.9", false)}]"))
    }
}
