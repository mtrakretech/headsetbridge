package app.headsetbridge.core

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.provider.Settings
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch
import uniffi.hb_core_ffi.ConnState
import uniffi.hb_core_ffi.HbListener
import uniffi.hb_core_ffi.HbSender

/** App-wide owner of the Rust sender, settings, discovery and the PC link state. */
object CoreBridge {
    private lateinit var appContext: Context
    private lateinit var store: PairedPcStore
    lateinit var settings: AppSettings
        private set
    lateinit var discovery: Discovery
        private set
    lateinit var sender: HbSender
        private set
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private val _state = MutableStateFlow<ConnState>(ConnState.Idle)
    val state: StateFlow<ConnState> = _state
    private val _streaming = MutableStateFlow(false)
    val streaming: StateFlow<Boolean> = _streaming
    private val _pcPlaying = MutableStateFlow(false)
    /** The PC reports its own media playing. */
    val pcPlaying: StateFlow<Boolean> = _pcPlaying
    private val _saved = MutableStateFlow<PairedPc?>(null)
    val savedPc: StateFlow<PairedPc?> = _saved
    /** Name of the PC we are connected/paired to, from discovery when known. */
    private val _pcName = MutableStateFlow<String?>(null)
    val pcName: StateFlow<String?> = _pcName

    lateinit var deviceName: String
        private set

    fun init(context: Context) {
        if (::sender.isInitialized) return
        appContext = context.applicationContext
        store = PairedPcStore(appContext)
        settings = AppSettings(appContext)
        discovery = Discovery(appContext)
        deviceName = Settings.Global.getString(appContext.contentResolver, "device_name")?.takeIf { it.isNotBlank() }
            ?: "${Build.MANUFACTURER.replaceFirstChar { it.uppercase() }} ${Build.MODEL}"
        PrivacyGuard(appContext).recoverIfStale()
        _saved.value = store.load()
        sender = HbSender(appContext.filesDir.absolutePath, deviceName)
        sender.setListener(object : HbListener {
            override fun onStateChanged(state: ConnState) {
                _state.value = state
                if (state is ConnState.Connected) {
                    sender.serverFingerprintHex()?.let { fp ->
                        if (store.load()?.fingerprintHex != fp) {
                            store.setFingerprint(fp)
                            _saved.value = store.load()
                        }
                    }
                }
            }

            override fun onPcAudio(playing: Boolean) {
                _pcPlaying.value = playing
            }
        })
        // Two-way auto-pause, phone side: hold audio focus while the PC plays, so phone apps pause.
        scope.launch {
            combine(_pcPlaying, settings.pauseWhenPcPlays, _streaming) { pc, enabled, streaming -> pc && enabled && streaming }
                .collect { if (it) holdFocus() else dropFocus() }
        }
        // Follow the paired PC around the network: same fingerprint, new address → reconnect there.
        scope.launch {
            discovery.found.collect { list ->
                val saved = store.load() ?: return@collect
                val match = list.firstOrNull { it.fp == saved.fingerprintHex } ?: return@collect
                _pcName.value = match.name
                val needsReconnect = match.host != saved.host || match.port != saved.port
                if (needsReconnect && settings.autoConnect.value) {
                    store.updateAddress(match.host, match.port)
                    _saved.value = store.load()
                    connectSaved()
                }
            }
        }
        if (settings.autoConnect.value) {
            store.load()?.takeIf { it.fingerprintHex != null }?.let { connectSaved() }
        }
    }

    private fun connectSaved() {
        val pc = store.load() ?: return
        scope.launch {
            runCatching { sender.connect(pc.host, pc.port.toUShort(), pc.fingerprintHex) }
            sender.setRemoteVolume(settings.remoteVolume.value)
            sender.setRemoteMute(settings.remoteMuted.value)
        }
    }

    /** Connect to a manually entered address (pairs on first use). */
    fun connect(host: String, port: Int) {
        store.save(PairedPc(host, port, null))
        _saved.value = store.load()
        _pcName.value = null
        connectSaved()
    }

    /** Connect to a PC found on the network; keeps the pin if it is the paired PC. */
    fun connect(pc: FoundPc) {
        val saved = store.load()
        if (saved?.fingerprintHex == pc.fp) store.updateAddress(pc.host, pc.port) else store.save(PairedPc(pc.host, pc.port, null))
        _saved.value = store.load()
        _pcName.value = pc.name
        connectSaved()
    }

    fun forgetPc() {
        sender.disconnect()
        store.clear()
        _saved.value = null
        _pcName.value = null
        _state.value = ConnState.Idle
    }

    fun handle(): Long = sender.handle().toLong()

    fun startStream() {
        sender.startStream(settings.latencyMode.value)
        _streaming.value = true
    }

    fun stopStream() {
        sender.stopStream()
        _streaming.value = false
    }

    fun setRemoteVolume(v: Float) {
        settings.setRemoteVolume(v)
        sender.setRemoteVolume(v)
    }

    fun setRemoteMuted(m: Boolean) {
        settings.setRemoteMuted(m)
        sender.setRemoteMute(m)
    }

    fun framesPerBuffer(): Int = if (settings.latencyMode.value == uniffi.hb_core_ffi.LatencyMode.LOW) 240 else 480

    private var focus: AudioFocusRequest? = null

    private fun holdFocus() {
        if (focus != null) return
        val am = appContext.getSystemService(AudioManager::class.java)
        val req = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
            .setOnAudioFocusChangeListener { }
            .build()
        if (am.requestAudioFocus(req) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED) focus = req
    }

    private fun dropFocus() {
        val req = focus ?: return
        appContext.getSystemService(AudioManager::class.java).abandonAudioFocusRequest(req)
        focus = null
    }
}
