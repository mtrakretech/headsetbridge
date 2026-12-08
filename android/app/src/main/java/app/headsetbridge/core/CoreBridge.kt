package app.headsetbridge.core

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.BatteryManager
import android.os.Build
import android.os.SystemClock
import android.view.KeyEvent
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
import uniffi.hb_core_ffi.MediaCmd

/** What a media player shows (the PC's, or ours as sent to the PC). */
data class NowPlaying(val app: String, val title: String, val artist: String, val playing: Boolean)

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

    private val _pcStream = MutableStateFlow(false)
    /** The PC is sending its sound and we are playing it. */
    val pcStream: StateFlow<Boolean> = _pcStream
    private val _pcNowPlaying = MutableStateFlow<NowPlaying?>(null)
    val pcNowPlaying: StateFlow<NowPlaying?> = _pcNowPlaying
    private var lastBattery: Pair<Int, Boolean>? = null
    private var lastNowPlaying: NowPlaying? = null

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

            override fun onMediaCommand(cmd: MediaCmd) = pressMediaKey(cmd)

            override fun onPcStream(active: Boolean) {
                _pcStream.value = active
                if (active) {
                    // The PC may start this itself: remember it like a toggle on the phone.
                    if (!settings.pcAudio.value) settings.setPcAudio(true)
                    PcAudioPlayer.start(handle())
                } else {
                    PcAudioPlayer.stop()
                }
            }

            override fun onPcNowPlaying(app: String, title: String, artist: String, playing: Boolean) {
                _pcNowPlaying.value = if (title.isEmpty() && !playing) null else NowPlaying(app, title, artist, playing)
            }
        })
        watchBattery()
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
            // A new connection starts with a fresh engine: replay everything sticky.
            sender.setRemoteVolume(settings.remoteVolume.value)
            sender.setRemoteMute(settings.remoteMuted.value)
            if (settings.pcAudio.value) sender.requestPcAudio(true)
            lastBattery?.let { (p, c) -> sender.battery(p.toUByte(), c) }
            lastNowPlaying?.let { sender.nowPlaying(it.app, it.title, it.artist, it.playing) }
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

    /** Play (or stop playing) the PC's sound on this phone. */
    fun setPcAudio(on: Boolean) {
        settings.setPcAudio(on)
        sender.requestPcAudio(on)
        if (!on) {
            PcAudioPlayer.stop()
            _pcStream.value = false
        }
    }

    fun notify(id: String, app: String, title: String, text: String, call: Boolean) {
        if (::sender.isInitialized) sender.notify(id, app, title, text, call)
    }

    fun notifyRemoved(id: String) {
        if (::sender.isInitialized) sender.notifyRemoved(id)
    }

    /** Our media player's state, for the PC's "now playing" card (sent only when it changes). */
    fun reportNowPlaying(app: String, title: String, artist: String, playing: Boolean) {
        val np = NowPlaying(app, title, artist, playing)
        if (np == lastNowPlaying || !::sender.isInitialized) return
        lastNowPlaying = np
        sender.nowPlaying(app, title, artist, playing)
    }

    /** Press a media button on the PC's player. */
    fun pcMedia(cmd: MediaCmd) = sender.mediaCommand(cmd)

    private fun pressMediaKey(cmd: MediaCmd) {
        val code = when (cmd) {
            MediaCmd.PLAY_PAUSE -> KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE
            MediaCmd.NEXT -> KeyEvent.KEYCODE_MEDIA_NEXT
            MediaCmd.PREVIOUS -> KeyEvent.KEYCODE_MEDIA_PREVIOUS
        }
        val am = appContext.getSystemService(AudioManager::class.java)
        val t = SystemClock.uptimeMillis()
        am.dispatchMediaKeyEvent(KeyEvent(t, t, KeyEvent.ACTION_DOWN, code, 0))
        am.dispatchMediaKeyEvent(KeyEvent(t, t, KeyEvent.ACTION_UP, code, 0))
    }

    private fun watchBattery() {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
                val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, 100)
                if (level < 0 || scale <= 0) return
                val status = intent.getIntExtra(BatteryManager.EXTRA_STATUS, -1)
                val charging = status == BatteryManager.BATTERY_STATUS_CHARGING || status == BatteryManager.BATTERY_STATUS_FULL
                val b = (level * 100 / scale) to charging
                if (b == lastBattery) return
                lastBattery = b
                sender.battery(b.first.toUByte(), b.second)
            }
        }
        val filter = IntentFilter(Intent.ACTION_BATTERY_CHANGED)
        if (Build.VERSION.SDK_INT >= 33) appContext.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
        else appContext.registerReceiver(receiver, filter)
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
