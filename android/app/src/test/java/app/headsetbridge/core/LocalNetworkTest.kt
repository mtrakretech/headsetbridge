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
}
