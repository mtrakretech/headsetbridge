package app.headsetbridge.capture

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import android.os.PowerManager
import android.os.Process
import app.headsetbridge.MainActivity
import app.headsetbridge.R
import app.headsetbridge.core.PrivacyGuard
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch
import uniffi.hb_core_ffi.ConnState
import app.headsetbridge.core.CoreBridge
import app.headsetbridge.core.NativeAudio
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * Captures what other apps play (media, games, unknown usages) and feeds hb-core.
 * One MediaProjection consent lasts the whole session: network loss only changes the
 * sender's connection state, it never stops capture.
 */
class CaptureService : Service() {
    companion object {
        private const val CHANNEL = "streaming"
        private const val NOTIF_ID = 1
        private const val ACTION_STOP = "app.headsetbridge.STOP"
        private const val ACTION_TOGGLE_MUTE = "app.headsetbridge.TOGGLE_MUTE"
        private const val ACTION_TOGGLE_PLAY = "app.headsetbridge.TOGGLE_PLAY"
        private const val EXTRA_RESULT = "projection"
        private const val SAMPLE_RATE = 48000
        private const val TAG = "HbCapture"

        fun start(context: Context, projectionData: Intent) {
            context.startForegroundService(Intent(context, CaptureService::class.java).putExtra(EXTRA_RESULT, projectionData))
        }

        fun stop(context: Context) {
            context.startService(Intent(context, CaptureService::class.java).setAction(ACTION_STOP))
        }
    }

    @Volatile private var running = false
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private var watchJob: Job? = null
    private val privacy by lazy { PrivacyGuard(this) }
    private val mainHandler = Handler(Looper.getMainLooper())
    private var worker: Thread? = null
    private var projection: MediaProjection? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null
    private var wifiPerfLock: WifiManager.WifiLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopSelf()
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_TOGGLE_PLAY) {
            CoreBridge.togglePhoneMedia()
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_TOGGLE_MUTE) {
            CoreBridge.setRemoteMuted(!CoreBridge.settings.remoteMuted.value)
            return START_NOT_STICKY
        }
        startForeground(NOTIF_ID, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        if (running) return START_NOT_STICKY
        val data = projectionData(intent)
        if (data == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        val mp = getSystemService(MediaProjectionManager::class.java).getMediaProjection(android.app.Activity.RESULT_OK, data)
        if (mp == null) {
            stopSelf()
            return START_NOT_STICKY
        }
        mp.registerCallback(object : MediaProjection.Callback() {
            override fun onStop() { stopSelf() }
        }, null)
        projection = mp
        acquireLocks()
        CoreBridge.discovery.acquire()
        applyPrivacy()
        CoreBridge.startStream()
        running = true
        watchJob = scope.launch {
            combine(
                CoreBridge.shownState, CoreBridge.settings.remoteMuted, CoreBridge.pcName,
                CoreBridge.settings.privacyMode, CoreBridge.settings.silenceAll, CoreBridge.pcStream,
                CoreBridge.phonePlaying,
            ) { _ -> Unit }
                .collect {
                    // Privacy options can be switched while streaming.
                    applyPrivacy()
                    getSystemService(NotificationManager::class.java).notify(NOTIF_ID, notification())
                }
        }
        worker = Thread({ captureLoop(mp) }, "hb-capture").also { it.start() }
        return START_NOT_STICKY
    }

    /**
     * Phone silent while its sound goes to the PC. Media stays audible while the PC's sound
     * plays here (that is what the user wants to hear); notifications/ring follow "silence all".
     */
    private fun applyPrivacy() {
        val s = CoreBridge.settings
        val on = s.privacyMode.value
        // Notification sounds: the phone stays quiet and the PC chimes/rings in the headset.
        val stuck = privacy.apply(music = on && !CoreBridge.pcStream.value, others = s.silenceAll.value)
        CoreBridge.reportSilenceStuck(stuck.any { it != android.media.AudioManager.STREAM_MUSIC })
    }

    private fun projectionData(intent: Intent?): Intent? = when {
        intent == null -> null
        Build.VERSION.SDK_INT >= 33 -> intent.getParcelableExtra(EXTRA_RESULT, Intent::class.java)
        else -> @Suppress("DEPRECATION") intent.getParcelableExtra(EXTRA_RESULT)
    }

    private fun captureLoop(mp: MediaProjection) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        val frames = CoreBridge.framesPerBuffer()
        val bytes = frames * 4
        val buf = ByteBuffer.allocateDirect(bytes).order(ByteOrder.LITTLE_ENDIAN)
        val handle = CoreBridge.handle()
        while (running) {
            val record = try {
                openRecord(mp, bytes).also { it.startRecording() }
            } catch (e: Exception) {
                // Permission revoked, projection gone, or audio server busy: nothing to capture.
                Log.e(TAG, "cannot start capture", e)
                break
            }
            try {
                val err = readUntilError(record, buf, bytes, frames, handle)
                if (err != AudioRecord.ERROR_DEAD_OBJECT) break
                // The audio server restarted: reopen after a short pause.
                Thread.sleep(200)
            } finally {
                runCatching { record.stop() }
                record.release()
            }
        }
        if (running) mainHandler.post { stopSelf() }
    }

    /** Reads frames until stopped (returns 0) or AudioRecord fails (returns its error code). */
    private fun readUntilError(record: AudioRecord, buf: ByteBuffer, bytes: Int, frames: Int, handle: Long): Int {
        while (running) {
            buf.clear()
            var read = 0
            while (read < bytes && running) {
                buf.position(read)
                val n = record.read(buf, bytes - read, AudioRecord.READ_BLOCKING)
                if (n < 0) return n
                read += n
            }
            if (read == bytes) NativeAudio.pushPcm(handle, buf, frames)
        }
        return 0
    }

    @SuppressLint("MissingPermission") // checked by MainActivity before consent; failures are caught
    private fun openRecord(mp: MediaProjection, bytes: Int): AudioRecord {
        val config = AudioPlaybackCaptureConfiguration.Builder(mp)
            .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
            .addMatchingUsage(AudioAttributes.USAGE_GAME)
            .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
            .build()
        val record = AudioRecord.Builder()
            .setAudioFormat(
                AudioFormat.Builder().setSampleRate(SAMPLE_RATE).setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setChannelMask(AudioFormat.CHANNEL_IN_STEREO).build()
            )
            .setBufferSizeInBytes(maxOf(bytes * 4, AudioRecord.getMinBufferSize(SAMPLE_RATE, AudioFormat.CHANNEL_IN_STEREO, AudioFormat.ENCODING_PCM_16BIT)))
            .setAudioPlaybackCaptureConfig(config)
            .build()
        return record
    }

    private fun acquireLocks() {
        wakeLock = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "headsetbridge:capture").apply { acquire() }
        @Suppress("DEPRECATION")
        wifiLock = getSystemService(WifiManager::class.java)
            .createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "headsetbridge:capture").apply { acquire() }
        // LOW_LATENCY only works while our app is on screen. With the screen off Wi-Fi
        // power save then held packets back for 100-300 ms and the PC cut out, even at full
        // signal. HIGH_PERF keeps the radio awake in the background too.
        @Suppress("DEPRECATION")
        wifiPerfLock = getSystemService(WifiManager::class.java)
            .createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "headsetbridge:capture-bg").apply { setReferenceCounted(false); acquire() }
    }

    private fun notification(): Notification {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "Streaming to PC", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val stop = PendingIntent.getService(this, 1, Intent(this, CaptureService::class.java).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE)
        val mute = PendingIntent.getService(this, 2, Intent(this, CaptureService::class.java).setAction(ACTION_TOGGLE_MUTE), PendingIntent.FLAG_IMMUTABLE)
        val play = PendingIntent.getService(this, 3, Intent(this, CaptureService::class.java).setAction(ACTION_TOGGLE_PLAY), PendingIntent.FLAG_IMMUTABLE)
        val playing = CoreBridge.phonePlaying.value
        val muted = CoreBridge.settings.remoteMuted.value
        val pc = CoreBridge.pcName.value ?: "your PC"
        val title = when (CoreBridge.shownState.value) {
            is ConnState.Connected -> if (muted) "Muted on $pc" else "Playing on $pc"
            is ConnState.AwaitingApproval -> "Approve this phone on $pc"
            else -> "Reconnecting to $pc…"
        }
        val s = CoreBridge.settings
        val text = when {
            CoreBridge.pcStream.value -> "Playing your PC's sound here"
            s.privacyMode.value && s.silenceAll.value -> "Phone fully silent · media, alerts and calls go to the PC"
            s.silenceAll.value -> "Notification sounds play on the PC"
            s.privacyMode.value -> "Phone speaker silent · sound goes to the PC"
            else -> "Sound plays on the phone and the PC"
        }
        return Notification.Builder(this, CHANNEL)
            .setContentTitle(title)
            .setContentText(text)
            .setSmallIcon(R.drawable.ic_headphones)
            .setColor(0xFF7C5CFF.toInt())
            .setContentIntent(open)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_TRANSPORT)
            .addAction(Notification.Action.Builder(null, if (playing) "Pause" else "Play", play).build())
            .addAction(Notification.Action.Builder(null, if (muted) "Unmute" else "Mute", mute).build())
            .addAction(Notification.Action.Builder(null, "Stop", stop).build())
            .build()
    }

    override fun onDestroy() {
        running = false
        watchJob?.cancel()
        if (projection != null) {
            privacy.release()
            CoreBridge.reportSilenceStuck(false)
            CoreBridge.discovery.release()
        }
        worker?.join(500)
        CoreBridge.stopStream()
        projection?.stop()
        wakeLock?.takeIf { it.isHeld }?.release()
        wifiLock?.takeIf { it.isHeld }?.release()
        wifiPerfLock?.takeIf { it.isHeld }?.release()
        super.onDestroy()
    }
}
