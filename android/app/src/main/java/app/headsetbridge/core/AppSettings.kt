package app.headsetbridge.core

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.hb_core_ffi.LatencyMode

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
    /** This phone's playback volume on the PC (0.0–1.5). */
    val remoteVolume: StateFlow<Float> = _volume
    private val _muted = MutableStateFlow(prefs.getBoolean(MUTED, false))
    val remoteMuted: StateFlow<Boolean> = _muted
    private val _mode = MutableStateFlow(
        runCatching { LatencyMode.valueOf(prefs.getString(MODE, null) ?: "") }.getOrDefault(LatencyMode.BALANCED)
    )
    val latencyMode: StateFlow<LatencyMode> = _mode

    fun setPrivacyMode(v: Boolean) { _privacy.value = v; prefs.edit().putBoolean(PRIVACY, v).apply() }
    fun setPauseWhenPcPlays(v: Boolean) { _pause.value = v; prefs.edit().putBoolean(PAUSE, v).apply() }
    fun setAutoConnect(v: Boolean) { _auto.value = v; prefs.edit().putBoolean(AUTO, v).apply() }
    fun setRemoteVolume(v: Float) { _volume.value = v; prefs.edit().putFloat(VOLUME, v).apply() }
    fun setRemoteMuted(v: Boolean) { _muted.value = v; prefs.edit().putBoolean(MUTED, v).apply() }
    fun setLatencyMode(m: LatencyMode) { _mode.value = m; prefs.edit().putString(MODE, m.name).apply() }

    private companion object {
        const val PRIVACY = "privacy_mode"
        const val PAUSE = "pause_when_pc_plays"
        const val AUTO = "auto_connect"
        const val VOLUME = "remote_volume"
        const val MUTED = "remote_muted"
        const val MODE = "latency_mode"
    }
}
