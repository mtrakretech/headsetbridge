package app.headsetbridge.core

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.hb_core_ffi.LatencyMode

/** Look of the live sound animation on the Stream tab. */
enum class WaveStyle(val label: String) { Bars("Bars"), Equalizer("Equalizer"), Ribbon("Ribbon"), Dots("Dots"), Orb("Orb") }

/** Phone-side preferences, observable by the UI and services. */
class AppSettings(context: Context) {
    private val prefs = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    private val _privacy = MutableStateFlow(prefs.getBoolean(PRIVACY, true))
    /** Keep the phone's own speaker silent while streaming. */
    val privacyMode: StateFlow<Boolean> = _privacy
    private val _pause = MutableStateFlow(prefs.getBoolean(PAUSE, true))
    /** Pause phone media while the PC's own media plays. */
    val pauseWhenPcPlays: StateFlow<Boolean> = _pause
    private val _auto = MutableStateFlow(prefs.getBoolean(AUTO, true))
    /** Reconnect to the paired PC automatically (also after its address changes). */
    val autoConnect: StateFlow<Boolean> = _auto
    private val _volume = MutableStateFlow(prefs.getFloat(VOLUME, 1.0f))
    /** This phone's playback volume on the PC (0.0–4.0; above 1.0 is a boost). */
    val remoteVolume: StateFlow<Float> = _volume
    private val _muted = MutableStateFlow(prefs.getBoolean(MUTED, false))
    val remoteMuted: StateFlow<Boolean> = _muted
    private val _mode = MutableStateFlow(
        runCatching { LatencyMode.valueOf(prefs.getString(MODE, null) ?: "") }.getOrDefault(LatencyMode.BALANCED)
    )
    val latencyMode: StateFlow<LatencyMode> = _mode
    private val _forward = MutableStateFlow(prefs.getBoolean(FORWARD, true))
    /** Send phone notifications and incoming calls to the PC. */
    val forwardNotifications: StateFlow<Boolean> = _forward
    private val _clipboard = MutableStateFlow(prefs.getBoolean(CLIPBOARD, false))
    /** Clipboard sync with the PC (text). Off unless turned on. */
    val clipboardSync: StateFlow<Boolean> = _clipboard
    private val _files = MutableStateFlow(prefs.getBoolean(FILE_SHARING, true))
    /** Send and receive files with the PC. */
    val fileSharing: StateFlow<Boolean> = _files
    private val _sms = MutableStateFlow(prefs.getBoolean(SMS_FROM_PC, false))
    /** The paired PC may send text messages through this phone. Off unless turned on. */
    val smsFromPc: StateFlow<Boolean> = _sms
    private val _offer = MutableStateFlow(prefs.getBoolean(OFFER_STREAM, false))
    /** Notify with a Stream button when the PC comes into reach. */
    val offerStream: StateFlow<Boolean> = _offer
    private val _away = MutableStateFlow(prefs.getBoolean(STOP_WHEN_AWAY, false))
    /** Stop streaming after the PC has been gone a few minutes. */
    val stopWhenAway: StateFlow<Boolean> = _away
    private val _silenceAll = MutableStateFlow(prefs.getBoolean(SILENCE_ALL, true))
    /** While streaming, also silence notification, ringtone and system sounds on the phone. */
    val silenceAll: StateFlow<Boolean> = _silenceAll
    private val _pcAudio = MutableStateFlow(prefs.getBoolean(PC_AUDIO, false))
    /** Play the PC's sound on this phone. */
    val pcAudio: StateFlow<Boolean> = _pcAudio
    private val _look = MutableStateFlow(Look.fromJson(prefs.getString(LOOK, null)))
    /** Colors, roundness and gradients (see [Look]). */
    val look: StateFlow<Look> = _look

    private val _autoStream = MutableStateFlow(prefs.getBoolean(AUTO_STREAM, false))
    /** Start streaming as soon as the app opens and the PC is connected. */
    val autoStream: StateFlow<Boolean> = _autoStream
    fun setAutoStream(v: Boolean) { _autoStream.value = v; prefs.edit().putBoolean(AUTO_STREAM, v).apply() }
    private val _wave = MutableStateFlow(runCatching { WaveStyle.valueOf(prefs.getString(WAVE, null) ?: "") }.getOrDefault(WaveStyle.Bars))
    val waveStyle: StateFlow<WaveStyle> = _wave
    fun setWaveStyle(v: WaveStyle) { _wave.value = v; prefs.edit().putString(WAVE, v.name).apply() }

    fun setPrivacyMode(v: Boolean) { _privacy.value = v; prefs.edit().putBoolean(PRIVACY, v).apply() }
    private val _pausePc = MutableStateFlow(prefs.getBoolean(PAUSE_PC, true))
    /** Pause the PC's own music and videos while this phone plays through it. */
    val pausePcWhilePlaying: StateFlow<Boolean> = _pausePc
    fun setPausePcWhilePlaying(v: Boolean) { _pausePc.value = v; prefs.edit().putBoolean(PAUSE_PC, v).apply() }
    fun setPauseWhenPcPlays(v: Boolean) { _pause.value = v; prefs.edit().putBoolean(PAUSE, v).apply() }
    fun setAutoConnect(v: Boolean) { _auto.value = v; prefs.edit().putBoolean(AUTO, v).apply() }
    fun setRemoteVolume(v: Float) { _volume.value = v; prefs.edit().putFloat(VOLUME, v).apply() }
    fun setRemoteMuted(v: Boolean) { _muted.value = v; prefs.edit().putBoolean(MUTED, v).apply() }
    fun setLatencyMode(m: LatencyMode) { _mode.value = m; prefs.edit().putString(MODE, m.name).apply() }
    fun setForwardNotifications(v: Boolean) { _forward.value = v; prefs.edit().putBoolean(FORWARD, v).apply() }
    fun setOfferStream(v: Boolean) { _offer.value = v; prefs.edit().putBoolean(OFFER_STREAM, v).apply() }
    fun setStopWhenAway(v: Boolean) { _away.value = v; prefs.edit().putBoolean(STOP_WHEN_AWAY, v).apply() }
    fun setFileSharing(v: Boolean) { _files.value = v; prefs.edit().putBoolean(FILE_SHARING, v).apply() }
    fun setSmsFromPc(v: Boolean) { _sms.value = v; prefs.edit().putBoolean(SMS_FROM_PC, v).apply() }
    fun setClipboardSync(v: Boolean) { _clipboard.value = v; prefs.edit().putBoolean(CLIPBOARD, v).apply() }
    fun setSilenceAll(v: Boolean) { _silenceAll.value = v; prefs.edit().putBoolean(SILENCE_ALL, v).apply() }
    fun setPcAudio(v: Boolean) { _pcAudio.value = v; prefs.edit().putBoolean(PC_AUDIO, v).apply() }
    private val _checkUpdates = MutableStateFlow(prefs.getBoolean(CHECK_UPDATES, true))
    /** Look for a new version on GitHub when the app opens. */
    val checkUpdates: StateFlow<Boolean> = _checkUpdates
    fun setCheckUpdates(v: Boolean) { _checkUpdates.value = v; prefs.edit().putBoolean(CHECK_UPDATES, v).apply() }
    private val _autoDownload = MutableStateFlow(prefs.getBoolean(AUTO_DOWNLOAD, true))
    /** Download a new version in the background as soon as it is found (installs only on tap). */
    val autoDownloadUpdates: StateFlow<Boolean> = _autoDownload
    fun setAutoDownloadUpdates(v: Boolean) { _autoDownload.value = v; prefs.edit().putBoolean(AUTO_DOWNLOAD, v).apply() }

    fun setLook(v: Look) { _look.value = v; prefs.edit().putString(LOOK, v.toJson()).apply() }

    private companion object {
        const val PRIVACY = "privacy_mode"
        const val CHECK_UPDATES = "check_updates"
        const val AUTO_DOWNLOAD = "auto_download_updates"
        const val PAUSE = "pause_when_pc_plays"
        const val PAUSE_PC = "pause_pc_while_playing"
        const val AUTO = "auto_connect"
        const val VOLUME = "remote_volume"
        const val MUTED = "remote_muted"
        const val MODE = "latency_mode"
        const val FORWARD = "forward_notifications"
        const val CLIPBOARD = "clipboard_sync"
        const val SMS_FROM_PC = "sms_from_pc"
        const val FILE_SHARING = "file_sharing"
        const val OFFER_STREAM = "offer_stream"
        const val STOP_WHEN_AWAY = "stop_when_away"
        const val SILENCE_ALL = "silence_all"
        const val PC_AUDIO = "pc_audio"
        const val LOOK = "look"
        const val AUTO_STREAM = "auto_stream"
        const val WAVE = "wave_style"
    }
}
