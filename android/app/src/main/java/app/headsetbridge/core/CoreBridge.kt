package app.headsetbridge.core

import android.content.Context
import android.os.Build
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.hb_core_ffi.ConnState
import uniffi.hb_core_ffi.HbListener
import uniffi.hb_core_ffi.HbSender
import uniffi.hb_core_ffi.LatencyMode

/** App-wide owner of the Rust sender. */
object CoreBridge {
    private lateinit var store: PairedPcStore
    lateinit var sender: HbSender
        private set
    private val _state = MutableStateFlow<ConnState>(ConnState.Idle)
    val state: StateFlow<ConnState> = _state
    private val _streaming = MutableStateFlow(false)
    val streaming: StateFlow<Boolean> = _streaming
    var mode: LatencyMode = LatencyMode.BALANCED

    val deviceName: String get() = Build.MODEL ?: "Android phone"

    fun init(context: Context) {
        if (::sender.isInitialized) return
        store = PairedPcStore(context)
        sender = HbSender(context.filesDir.absolutePath, deviceName)
        sender.setListener(object : HbListener {
            override fun onStateChanged(state: ConnState) {
                _state.value = state
                if (state is ConnState.Connected) {
                    sender.serverFingerprintHex()?.let { fp ->
                        if (store.load()?.fingerprintHex != fp) store.setFingerprint(fp)
                    }
                }
            }
        })
        // Reconnect to the PC we paired with before.
        store.load()?.takeIf { it.fingerprintHex != null }?.let { connect(it.host, it.port) }
    }

    fun savedPc(): PairedPc? = store.load()

    fun connect(host: String, port: Int) {
        store.save(PairedPc(host, port, null))
        val pin = store.load()?.fingerprintHex
        sender.connect(host, port.toUShort(), pin)
    }

    fun forgetPc() {
        sender.disconnect()
        store.clear()
        _state.value = ConnState.Idle
    }

    fun handle(): Long = sender.handle().toLong()

    fun startStream() {
        sender.startStream(mode)
        _streaming.value = true
    }

    fun stopStream() {
        sender.stopStream()
        _streaming.value = false
    }

    fun framesPerBuffer(): Int = if (mode == LatencyMode.LOW) 240 else 480
}
