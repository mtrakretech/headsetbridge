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
    /** The user's names for PCs and the PCs they hid. */
    lateinit var labels: PcLabels
        private set
    lateinit var sender: HbSender
        private set
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private val _state = MutableStateFlow<ConnState>(ConnState.Idle)
    val state: StateFlow<ConnState> = _state
    private val _shownState = MutableStateFlow<ConnState>(ConnState.Idle)
    /**
     * [state] for the screen: a link that blips (Wi-Fi power save, a lost packet burst) and
     * comes back within a few seconds keeps showing "Connected" instead of flickering.
     */
    val shownState: StateFlow<ConnState> = _shownState
    private var graceJob: kotlinx.coroutines.Job? = null
    private fun showState(s: ConnState) {
        val wasConnected = _shownState.value is ConnState.Connected
        val blip = s is ConnState.Connecting || s is ConnState.Disconnected
        graceJob?.cancel()
        if (wasConnected && blip) {
            graceJob = scope.launch {
                kotlinx.coroutines.delay(4000)
                _shownState.value = _state.value
            }
        } else {
            _shownState.value = s
        }
    }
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
    private val _pcProgress = MutableStateFlow<Playback?>(null)
    /** Where the PC's player is in its track. */
    val pcProgress: StateFlow<Playback?> = _pcProgress
    private val _pcVolume = MutableStateFlow<Pair<Float, Boolean>?>(null)
    /** The PC's output volume (0–1) and mute. */
    val pcVolume: StateFlow<Pair<Float, Boolean>?> = _pcVolume

    fun pcSeek(ms: Long) {
        _pcProgress.value = _pcProgress.value?.copy(positionMs = ms, atMs = android.os.SystemClock.elapsedRealtime())
        scope.launch { sender.seekTo(ms.coerceAtLeast(0).toULong()) }
    }

    fun setPcVolume(level: Float) {
        _pcVolume.value = level to (_pcVolume.value?.second ?: false)
        scope.launch { sender.setPcVolume(level) }
    }

    private var lastBattery: Pair<Int, Boolean>? = null
    private var lastNowPlaying: NowPlaying? = null
    private val _phonePlaying = MutableStateFlow(false)
    /** The phone's own media player is playing (for the notification's Pause/Play button). */
    val phonePlaying: StateFlow<Boolean> = _phonePlaying

    lateinit var deviceName: String
        private set

    fun init(context: Context) {
        if (::sender.isInitialized) return
        appContext = context.applicationContext
        ClipHistory.init(appContext)
        app.headsetbridge.ui.AppIcon.init(appContext)
        store = PairedPcStore(appContext)
        settings = AppSettings(appContext)
        discovery = Discovery(appContext)
        labels = PcLabels(appContext)
        // Work on Wi-Fi without internet: keep our sockets on the local network.
        runCatching { LocalNetwork(appContext) { discovery.refresh() }.start() }
        deviceName = Settings.Global.getString(appContext.contentResolver, "device_name")?.takeIf { it.isNotBlank() }
            ?: "${Build.MANUFACTURER.replaceFirstChar { it.uppercase() }} ${Build.MODEL}"
        PrivacyGuard(appContext).recoverIfStale()
        _saved.value = store.load()
        sender = HbSender(appContext.filesDir.absolutePath, deviceName)
        sender.setListener(object : HbListener {
            override fun onStateChanged(state: ConnState) {
                _state.value = state
                showState(state)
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
                    val since = android.os.SystemClock.elapsedRealtime() - lastPcToggle
                    when (PcStreamPolicy.onStart(settings.pcAudio.value, since)) {
                        PcStreamPolicy.Refuse -> {
                            _pcStream.value = false
                            sender.requestPcAudio(false)
                            return
                        }
                        // The PC started this itself: remember it like a toggle on the phone.
                        PcStreamPolicy.AcceptFromPc -> settings.setPcAudio(true)
                        PcStreamPolicy.Play -> {}
                    }
                    PcAudioPlayer.start(handle(), appContext)
                } else {
                    PcAudioPlayer.stop()
                }
            }

            override fun onPcProgress(positionMs: ULong, lengthMs: ULong) {
                _pcProgress.value = Playback(
                    positionMs.toLong(), lengthMs.toLong(), android.os.SystemClock.elapsedRealtime(),
                    _pcNowPlaying.value?.playing ?: true,
                )
            }

            override fun onPcVolume(level: Float, muted: Boolean) {
                _pcVolume.value = level to muted
            }

            override fun onDismissNotify(id: String) {
                notifyActions?.dismiss(id)
            }

            override fun onReplyNotify(id: String, text: String) {
                notifyActions?.reply(id, text)
            }

            override fun onSendSms(id: ULong, to: String, text: String) {
                scope.launch(kotlinx.coroutines.Dispatchers.Main) {
                    Sms.send(appContext, to, text) { err -> sender.smsResult(id, err) }
                }
            }

            override fun onFileEvent(id: ULong, outgoing: Boolean, name: String, done: ULong, size: ULong, savedPath: String?, error: String?) {
                Files.onEvent(appContext, id, outgoing, name, done, size, savedPath, error)
            }

            override fun onClipboard(text: String) {
                if (!settings.clipboardSync.value) return
                lastClip = text
                _lastClip.value = text
                ClipHistory.add(text, fromPc = true)
                scope.launch(kotlinx.coroutines.Dispatchers.Main) {
                    runCatching {
                        appContext.getSystemService(android.content.ClipboardManager::class.java)
                            .setPrimaryClip(android.content.ClipData.newPlainText("From PC", text))
                    }
                }
            }

            override fun onFindPhone(on: Boolean) {
                FindPhone.set(appContext, on)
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
                _pcName.value = labels.state.value.nameFor(match.fp, match.name)
                val needsReconnect = match.host != saved.host || match.port != saved.port
                // Never tear down a working link: a PC with several addresses (Wi-Fi + Ethernet,
                // VPN, Docker) is announced under each in turn, which used to reconnect in a loop.
                val healthy = _state.value is ConnState.Connected || _state.value is ConnState.AwaitingApproval ||
                    _state.value is ConnState.Connecting
                if (needsReconnect && !healthy && settings.autoConnect.value) {
                    store.updateAddress(match.host, match.port)
                    _saved.value = store.load()
                    connectSaved()
                }
            }
        }
        AutoRules.start(appContext, scope)
        scope.launch { settings.fileSharing.collect { sender.setAcceptFiles(it) } }
        // Keep home-screen widgets current.
        scope.launch {
            combine(_state, _streaming, _pcName) { a, b, c -> Triple(a, b, c) }
                .collect { runCatching { app.headsetbridge.capture.StreamWidget.refresh(appContext) } }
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
            // Only the "off" choice is sent: the PC pauses by default, and older PCs don't
            // know this message.
            if (!settings.pausePcWhilePlaying.value) sender.setPausePcMedia(false)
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
        // Tapping the PC we are already connected to must not drop the connection.
        if (saved?.fingerprintHex == pc.fp && _state.value is ConnState.Connected) return
        if (saved?.fingerprintHex == pc.fp) store.updateAddress(pc.host, pc.port) else store.save(PairedPc(pc.host, pc.port, null))
        _saved.value = store.load()
        _pcName.value = labels.state.value.nameFor(pc.fp, pc.name)
        connectSaved()
    }

    /** Give a PC your own name on this phone (blank = its own name). */
    fun renamePc(pc: FoundPc, name: String) {
        labels.rename(pc.fp, name)
        if (store.load()?.fingerprintHex == pc.fp) _pcName.value = labels.state.value.nameFor(pc.fp, pc.name)
    }

    /** Hide a PC you don't use from the list (it can be shown again). */
    fun hidePc(fp: String, hidden: Boolean) = labels.setHidden(fp, hidden)

    fun forgetPc() {
        sender.disconnect()
        store.clear()
        _saved.value = null
        _pcName.value = null
        _state.value = ConnState.Idle
        showState(ConnState.Idle)
    }

    fun handle(): Long = sender.nativeHandle().toLong()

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

    fun setPausePcWhilePlaying(on: Boolean) {
        settings.setPausePcWhilePlaying(on)
        scope.launch { sender.setPausePcMedia(on) }
    }

    fun setRemoteMuted(m: Boolean) {
        settings.setRemoteMuted(m)
        sender.setRemoteMute(m)
    }

    /** Panic button: stop streaming to the PC and stop the PC's sound here. */
    fun stopEverything(ctx: android.content.Context) {
        app.headsetbridge.capture.CaptureService.stop(ctx)
        if (settings.pcAudio.value || _pcStream.value) setPcAudio(false)
    }

    private val _silenceStuck = MutableStateFlow(false)
    /** "Silence everything" is on but the phone kept its ringtone/notification sound. */
    val silenceStuck: StateFlow<Boolean> = _silenceStuck
    fun reportSilenceStuck(stuck: Boolean) { _silenceStuck.value = stuck }

    @Volatile private var lastPcToggle = 0L

    /** Play (or stop playing) the PC's sound on this phone. Never blocks the caller. */
    fun setPcAudio(on: Boolean) {
        lastPcToggle = android.os.SystemClock.elapsedRealtime()
        settings.setPcAudio(on)
        if (!on) _pcStream.value = false
        scope.launch {
            sender.requestPcAudio(on)
            if (!on) PcAudioPlayer.stop()
        }
    }

    /** What the notification listener does when the PC clears or answers a notification. */
    interface NotifyActions {
        fun dismiss(id: String)
        fun reply(id: String, text: String)
    }

    @Volatile var notifyActions: NotifyActions? = null

    fun notify(id: String, app: String, title: String, text: String, call: Boolean, canReply: Boolean = false) {
        if (!::sender.isInitialized) return
        sender.notify(id, app, title, text, call)
        if (canReply) sender.notifyActions(id, true)
    }

    @Volatile private var lastClip: String? = null

    /** Sends chosen text to the PC's clipboard (from the clipboard manager). */
    fun sendClipText(text: String) {
        if (!::sender.isInitialized) return
        lastClip = text
        _lastClip.value = text
        sender.clipboard(text)
    }

    fun isConnected() = _state.value is ConnState.Connected

    private val _lastClip = MutableStateFlow<String?>(null)
    /** The last text synced either way, for the Share tab. */
    val lastClipShown: StateFlow<String?> = _lastClip

    /** Sends a file copy to the PC; the copy is deleted afterwards. */
    fun sendFile(path: String, name: String) {
        sender.sendFile(path, name, true)
    }

    fun cancelFile(id: ULong) = sender.cancelFile(id)

    /**
     * Sends the phone's clipboard text to the PC if it changed. Android lets apps read the
     * clipboard only while on screen, so this runs when HeadsetBridge comes to the front.
     */
    fun sendClipboardIfNew(ctx: Context) {
        if (!settings.clipboardSync.value || !::sender.isInitialized) return
        val clip = runCatching { ctx.getSystemService(android.content.ClipboardManager::class.java).primaryClip }.getOrNull() ?: return
        val item = clip.takeIf { it.itemCount > 0 }?.getItemAt(0) ?: return
        val mime = clip.description.takeIf { it.mimeTypeCount > 0 }?.getMimeType(0).orEmpty()
        // A picture we put there ourselves (from the PC or the history) is not new.
        if (item.uri?.authority == ctx.packageName + ".files") return
        if (item.uri != null && (mime.startsWith("image/") || ctx.contentResolver.getType(item.uri)?.startsWith("image/") == true)) {
            val key = item.uri.toString()
            if (key == lastClip) return
            lastClip = key
            scope.launch(kotlinx.coroutines.Dispatchers.IO) {
                runCatching {
                    val tmp = java.io.File(ctx.cacheDir, "clip-in-${System.nanoTime()}")
                    ctx.contentResolver.openInputStream(item.uri)!!.use { i -> tmp.outputStream().use { i.copyTo(it) } }
                    // Re-encode as PNG so the PC can read it whatever the source format.
                    val bmp = android.graphics.BitmapFactory.decodeFile(tmp.path) ?: return@runCatching
                    tmp.outputStream().use { bmp.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
                    val c = ClipHistory.addImage(tmp, fromPc = false)
                    ClipHistory.sendToPc(c)
                }
            }
            return
        }
        val text = runCatching { item.coerceToText(ctx)?.toString() }.getOrNull()
        if (text.isNullOrEmpty() || text == lastClip) return
        lastClip = text
        _lastClip.value = text
        ClipHistory.add(text, fromPc = false)
        sender.clipboard(text)
    }

    /** An image the PC copied: keep it in history and put it on the phone's clipboard. */
    fun onClipImage(file: java.io.File) {
        if (!settings.clipboardSync.value) { file.delete(); return }
        val c = ClipHistory.addImage(file, fromPc = true)
        lastClip = ClipHistory.uriFor(appContext, c).toString()
        scope.launch(kotlinx.coroutines.Dispatchers.Main) { runCatching { ClipHistory.copy(appContext, c) } }
    }

    /** Pauses (or resumes) whatever the phone is playing: the notification's Pause/Play button. */
    fun togglePhoneMedia() = pressMediaKey(MediaCmd.PLAY_PAUSE)

    fun notifyRemoved(id: String) {
        if (::sender.isInitialized) sender.notifyRemoved(id)
    }

    /** Our media player's state, for the PC's "now playing" card (sent only when it changes). */
    fun reportNowPlaying(app: String, title: String, artist: String, playing: Boolean) {
        val np = NowPlaying(app, title, artist, playing)
        _phonePlaying.value = playing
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
