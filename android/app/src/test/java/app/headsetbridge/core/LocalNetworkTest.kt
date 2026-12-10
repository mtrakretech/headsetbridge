package app.headsetbridge.core

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LocalNetworkTest {
    @Test
    fun bindsOnlyToWifiWithoutInternet() {
        assertTrue(LocalNetwork.shouldBind(wifiValidated = false))
        assertFalse(LocalNetwork.shouldBind(wifiValidated = true))
    }

    @Test
    fun namesLinkTypes() {
        org.junit.Assert.assertEquals("Bluetooth", LocalNetwork.linkType("bt-pan"))
        org.junit.Assert.assertEquals("USB", LocalNetwork.linkType("rndis0"))
        org.junit.Assert.assertEquals("Wi-Fi", LocalNetwork.linkType("wlan0"))
        org.junit.Assert.assertEquals(null, LocalNetwork.linkType("rmnet_data0"))
    }

    @Test
    fun findsLinkToPc() {
        val mine = listOf("Wi-Fi" to "192.168.1.20", "USB" to "192.168.42.7")
        org.junit.Assert.assertEquals("USB", LocalNetwork.linkTo("192.168.42.1", mine))
        org.junit.Assert.assertEquals("Wi-Fi", LocalNetwork.linkTo("192.168.1.5", mine))
        org.junit.Assert.assertEquals(null, LocalNetwork.linkTo("10.0.0.2", mine))
    }

    @Test
    fun waveIsFlatWhenSilent() {
        org.junit.Assert.assertEquals(0f, app.headsetbridge.ui.waveSample(0f, 0.5f), 0f)
        org.junit.Assert.assertTrue(app.headsetbridge.ui.waveSample(0.5f, 1f) > 0.5f)
    }
}
