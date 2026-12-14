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
    /** When each PC (by fingerprint) last answered, so PCs that left or changed address expire. */
    private val lastSeen = HashMap<String, Long>()
    private val cycle = object : Runnable {
        override fun run() {
            if (users == 0) return
            // Android caches resolved services and does not tell us when an address changes,
            // so browse again from scratch now and then and drop PCs that stopped answering.
            rebrowse()
            prune()
            main.postDelayed(this, CYCLE_MS)
        }
    }

    fun acquire() = main.post {
        users++
        if (users == 1) {
            start()
            main.postDelayed(cycle, CYCLE_MS)
        }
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

    /** Restart browsing without clearing the list, so fresh answers replace old addresses. */
    private fun rebrowse() {
        listener?.let { runCatching { nsd.stopServiceDiscovery(it) } }
        listener = null
        queue.clear()
        start(keepLock = true)
    }

    private fun prune() {
        val cutoff = android.os.SystemClock.elapsedRealtime() - EXPIRE_MS
        val keep = _found.value.filter { (lastSeen[it.fp] ?: 0L) >= cutoff }
        if (keep.size != _found.value.size) _found.value = keep
    }

    private fun start(keepLock: Boolean = false) {
        if (!keepLock || lock == null) lock = wifi.createMulticastLock("headsetbridge:mdns").apply { setReferenceCounted(false); acquire() }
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
        main.removeCallbacks(cycle)
        lastSeen.clear()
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
                toFound(s)?.let { pc ->
                    lastSeen[pc.fp] = android.os.SystemClock.elapsedRealtime()
                    // One row per PC: a fresh answer replaces its old address (and any older
                    // row under the same service name, e.g. after the PC got a new identity).
                    val old = _found.value
                    val idx = old.indexOfFirst { it.fp == pc.fp }
                    val rest = old.filterNot { it.fp == pc.fp || it.serviceName == pc.serviceName }
                    _found.value = if (idx >= 0 && idx <= rest.size) rest.toMutableList().apply { add(idx, pc) } else rest + pc
                }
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
        const val CYCLE_MS = 20_000L
        const val EXPIRE_MS = 65_000L
    }
}
