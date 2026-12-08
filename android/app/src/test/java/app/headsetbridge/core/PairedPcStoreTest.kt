package app.headsetbridge.core

import androidx.test.core.app.ApplicationProvider
import android.content.Context
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

// Plain Application: the real HbApp would load the native Rust library, which the JVM test host can't.
@RunWith(RobolectricTestRunner::class)
@Config(application = android.app.Application::class)
class PairedPcStoreTest {
    private val ctx: Context = ApplicationProvider.getApplicationContext()

    @Test
    fun emptyByDefault() {
        val s = PairedPcStore(ctx)
        assertNull(s.load())
    }

    @Test
    fun persistedPcSurvivesRecreate() {
        PairedPcStore(ctx).save(PairedPc("192.168.1.4", 47820, null))
        PairedPcStore(ctx).setFingerprint("ab".repeat(32))
        val back = PairedPcStore(ctx).load()
        assertEquals(PairedPc("192.168.1.4", 47820, "ab".repeat(32)), back)
    }

    @Test
    fun changingHostForgetsFingerprint() {
        val s = PairedPcStore(ctx)
        s.save(PairedPc("192.168.1.4", 47820, "cd".repeat(32)))
        s.save(PairedPc("10.0.0.2", 47820, null))
        assertNull(PairedPcStore(ctx).load()!!.fingerprintHex)
    }

    @Test
    fun updateHostKeepsFingerprint() {
        val store = PairedPcStore(ctx)
        store.save(PairedPc("192.168.1.4", 47820, null))
        store.setFingerprint("ab12")
        // Same PC (found by fingerprint) moved to a new address: keep the pin.
        store.updateAddress("192.168.1.9", 47820)
        assertEquals(PairedPc("192.168.1.9", 47820, "ab12"), store.load())
    }
}
