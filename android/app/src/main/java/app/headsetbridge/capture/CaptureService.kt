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
import android.os.IBinder
import android.os.PowerManager
import android.os.Process
import app.headsetbridge.MainActivity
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
        private const val EXTRA_RESULT = "projection"
        private const val SAMPLE_RATE = 48000

        fun start(context: Context, projectionData: Intent) {
            context.startForegroundService(Intent(context, CaptureService::class.java).putExtra(EXTRA_RESULT, projectionData))
        }

        fun stop(context: Context) {
            context.startService(Intent(context, CaptureService::class.java).setAction(ACTION_STOP))
        }
    }

    @Volatile private var running = false
    private var worker: Thread? = null
    private var projection: MediaProjection? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopSelf()
            return START_NOT_STICKY
        }
        startForeground(NOTIF_ID, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        val data = intent?.getParcelableExtra(EXTRA_RESULT, Intent::class.java)
        if (data == null || running) return START_NOT_STICKY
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
        CoreBridge.startStream()
        running = true
        worker = Thread({ captureLoop(mp) }, "hb-capture").also { it.start() }
        return START_NOT_STICKY
    }

    @SuppressLint("MissingPermission")
    private fun captureLoop(mp: MediaProjection) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        val frames = CoreBridge.framesPerBuffer()
        val bytes = frames * 4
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
        val buf = ByteBuffer.allocateDirect(bytes).order(ByteOrder.LITTLE_ENDIAN)
        val handle = CoreBridge.handle()
        record.startRecording()
        try {
            while (running) {
                buf.clear()
                var read = 0
                while (read < bytes && running) {
                    buf.position(read)
                    val n = record.read(buf, bytes - read, AudioRecord.READ_BLOCKING)
                    if (n <= 0) break
                    read += n
                }
                if (read == bytes) NativeAudio.pushPcm(handle, buf, frames)
            }
        } finally {
            record.stop()
            record.release()
        }
    }

    private fun acquireLocks() {
        wakeLock = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "headsetbridge:capture").apply { acquire() }
        @Suppress("DEPRECATION")
        wifiLock = getSystemService(WifiManager::class.java)
            .createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "headsetbridge:capture").apply { acquire() }
    }

    private fun notification(): Notification {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "Streaming to PC", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val stop = PendingIntent.getService(this, 1, Intent(this, CaptureService::class.java).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE)
        return Notification.Builder(this, CHANNEL)
            .setContentTitle("Phone audio → PC headset")
            .setContentText("Streaming to your PC")
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setContentIntent(open)
            .setOngoing(true)
            .addAction(Notification.Action.Builder(null, "Stop", stop).build())
            .build()
    }

    override fun onDestroy() {
        running = false
        worker?.join(500)
        CoreBridge.stopStream()
        projection?.stop()
        wakeLock?.takeIf { it.isHeld }?.release()
        wifiLock?.takeIf { it.isHeld }?.release()
        super.onDestroy()
    }
}
