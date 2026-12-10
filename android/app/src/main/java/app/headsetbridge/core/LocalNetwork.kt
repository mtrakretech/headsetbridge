package app.headsetbridge.core

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest

/**
 * Keeps phone↔PC traffic on the local Wi-Fi even when that Wi-Fi has no internet.
 * Without this, Android sends traffic over mobile data when the Wi-Fi isn't "validated",
 * and the PC can't be reached. With no Wi-Fi (the phone is the hotspot, or USB tethering)
 * nothing is bound and the phone's own routes reach the PC.
 */
class LocalNetwork(context: Context, private val onChange: () -> Unit) {
    private val cm = context.getSystemService(ConnectivityManager::class.java)
    private var bound: Network? = null

    fun start() {
        val req = NetworkRequest.Builder()
            .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
            .removeCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            .build()
        cm.registerNetworkCallback(req, object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                val want = if (shouldBind(caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED))) network else null
                if (want != bound) {
                    bound = want
                    cm.bindProcessToNetwork(want)
                    onChange()
                }
            }

            override fun onLost(network: Network) {
                if (network == bound) {
                    bound = null
                    cm.bindProcessToNetwork(null)
                    onChange()
                }
            }
        })
    }

    companion object {
        /**
         * Bind only to Wi-Fi that has no working internet: on normal Wi-Fi Android already
         * routes there, and leaving it unbound keeps updates working over any network.
         */
        fun shouldBind(wifiValidated: Boolean): Boolean = !wifiValidated

        /** What kind of link a network interface is, by its Android name. */
        fun linkType(ifName: String): String? = when {
            ifName.startsWith("bt-pan") || ifName.startsWith("bnep") -> "Bluetooth"
            ifName.startsWith("rndis") || ifName.startsWith("usb") || ifName.startsWith("ncm") -> "USB"
            ifName.startsWith("swlan") || ifName.startsWith("ap") || ifName.startsWith("softap") -> "Hotspot"
            ifName.startsWith("wlan") -> "Wi-Fi"
            else -> null
        }

        /** The link this phone uses to reach `host` (same /24 network), or null if unknown. */
        fun linkTo(host: String, addrs: List<Pair<String, String>> = addresses()): String? {
            val net = host.substringBeforeLast('.', "")
            if (net.isEmpty()) return null
            return addrs.firstOrNull { it.second.substringBeforeLast('.') == net }?.first
        }

        /** This phone's local IPv4 addresses with their link type, for "Connect by IP" on the PC side. */
        fun addresses(): List<Pair<String, String>> = runCatching {
            java.net.NetworkInterface.getNetworkInterfaces().toList().filter { it.isUp }.flatMap { ni ->
                val type = linkType(ni.name) ?: return@flatMap emptyList()
                ni.inetAddresses.toList().filterIsInstance<java.net.Inet4Address>().map { type to it.hostAddress.orEmpty() }
            }
        }.getOrDefault(emptyList())
    }
}
