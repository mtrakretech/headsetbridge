package app.headsetbridge.core

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.Handler
import android.os.Looper
import android.util.Log
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import java.net.Inet4Address

/** A PC announcing itself on the local network. `fp` identifies it across address changes. */
data class FoundPc(val serviceName: String, val name: String, val host: String, val port: Int, val fp: String)

/**
 * Finds PCs over mDNS (`_headsetbridge._udp`). Reference-counted: the screen and the
 * streaming service each hold it while they need it.
 */
class Discovery(context: Context) {
    private val nsd = context.getSystemService(NsdManager::class.java)
    private val wifi = context.applicationContext.getSystemService(WifiManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val _found = MutableStateFlow<List<FoundPc>>(emptyList())
    val found: StateFlow<List<FoundPc>> = _found

    private var users = 0
    private var listener: NsdManager.DiscoveryListener? = null
    private var lock: WifiManager.MulticastLock? = null
    private val queue = ArrayDeque<NsdServiceInfo>()
    private var resolving = false

    fun acquire() = main.post {
        users++
        if (users == 1) start()
    }

    fun release() = main.post {
        users = (users - 1).coerceAtLeast(0)
        if (users == 0) stop()
    }

    /** Restart browsing, e.g. after the network changed. */
    fun refresh() = main.post {
        if (users > 0) {
            stop()
            start()
        }
    }

    private fun start() {
        lock = wifi.createMulticastLock("headsetbridge:mdns").apply { setReferenceCounted(false); acquire() }
        val l = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(serviceType: String) {}
            override fun onDiscoveryStopped(serviceType: String) {}
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) { Log.w(TAG, "discovery failed $errorCode") }
            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}
            override fun onServiceFound(info: NsdServiceInfo) = main.post { queue.addLast(info); resolveNext() }.let {}
            override fun onServiceLost(info: NsdServiceInfo) = main.post {
                _found.value = _found.value.filterNot { it.serviceName == info.serviceName }
            }.let {}
        }
        listener = l
        runCatching { nsd.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, l) }
            .onFailure { Log.w(TAG, "discoverServices", it) }
    }

    private fun stop() {
        listener?.let { runCatching { nsd.stopServiceDiscovery(it) } }
        listener = null
        lock?.takeIf { it.isHeld }?.release()
        lock = null
        queue.clear()
        _found.value = emptyList()
    }

    @Suppress("DEPRECATION") // resolveService is the API available on every supported version
    private fun resolveNext() {
        if (resolving) return
        val info = queue.removeFirstOrNull() ?: return
        resolving = true
        nsd.resolveService(info, object : NsdManager.ResolveListener {
            override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) = main.post {
                resolving = false
                resolveNext()
            }.let {}

            override fun onServiceResolved(s: NsdServiceInfo) = main.post {
                resolving = false
                toFound(s)?.let { pc -> _found.value = _found.value.filterNot { it.fp == pc.fp } + pc }
                resolveNext()
            }.let {}
        })
    }

    @Suppress("DEPRECATION")
    private fun toFound(s: NsdServiceInfo): FoundPc? {
        val attrs = s.attributes
        val fp = attrs["fp"]?.toString(Charsets.UTF_8) ?: return null
        val name = attrs["name"]?.toString(Charsets.UTF_8) ?: s.serviceName
        val addr = s.host ?: return null
        if (addr !is Inet4Address) return null
        return FoundPc(s.serviceName, name, addr.hostAddress ?: return null, s.port, fp)
    }

    private companion object {
        const val SERVICE_TYPE = "_headsetbridge._udp."
        const val TAG = "HbDiscovery"
    }
}
