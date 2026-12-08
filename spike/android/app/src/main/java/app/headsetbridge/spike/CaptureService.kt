package app.headsetbridge.spike

import android.annotation.SuppressLint
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioPlaybackCaptureConfiguration
import android.media.AudioRecord
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.IBinder
import android.os.PowerManager
import android.os.Process
import android.os.SystemClock
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.nio.ByteBuffer

class CaptureService : Service() {
    companion object {
        @Volatile private var socket: DatagramSocket? = null
        @Volatile private var target: InetAddress? = null
        const val PORT = 47000

        fun sendMarker() {
            val s = socket ?: return
            val t = target ?: return
            val b = ByteBuffer.allocate(12).putInt(-1).putLong(SystemClock.elapsedRealtimeNanos() / 1000).array()
            Thread { runCatching { s.send(DatagramPacket(b, b.size, t, PORT)) } }.start()
        }
    }

    @Volatile private var running = false
    private var projection: MediaProjection? = null
    private var wake: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel("spike", "Spike", NotificationManager.IMPORTANCE_LOW))
        startForeground(
            1,
            Notification.Builder(this, "spike").setContentTitle("Streaming audio to PC")
                .setSmallIcon(android.R.drawable.ic_media_play).build(),
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION
        )
        val data = intent!!.getParcelableExtra("data", Intent::class.java)!!
        val host = intent.getStringExtra("host")!!
        projection = getSystemService(MediaProjectionManager::class.java)
            .getMediaProjection(Activity.RESULT_OK, data)!!.also {
                it.registerCallback(object : MediaProjection.Callback() {
                    override fun onStop() { stopSelf() }
                }, null)
            }
        wake = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "hb:spike").apply { acquire() }
        running = true
        Thread { loop(host) }.start()
        return START_NOT_STICKY
    }

    @SuppressLint("MissingPermission")
    private fun loop(host: String) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        val addr = InetAddress.getByName(host).also { target = it }
        val sock = DatagramSocket().also { socket = it }
        val cfg = AudioPlaybackCaptureConfiguration.Builder(projection!!)
            .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
            .addMatchingUsage(AudioAttributes.USAGE_GAME)
            .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN).build()
        val frames = 480
        val rec = AudioRecord.Builder()
            .setAudioFormat(
                AudioFormat.Builder().setSampleRate(48000).setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setChannelMask(AudioFormat.CHANNEL_IN_STEREO).build()
            )
            .setBufferSizeInBytes(frames * 4 * 4)
            .setAudioPlaybackCaptureConfig(cfg).build()
        rec.startRecording()
        val pkt = ByteBuffer.allocate(12 + frames * 4)
        val pcm = ByteArray(frames * 4)
        var seq = 0
        val dp = DatagramPacket(pkt.array(), pkt.capacity(), addr, PORT)
        while (running) {
            var off = 0
            while (off < pcm.size && running) {
                val r = rec.read(pcm, off, pcm.size - off)
                if (r <= 0) break
                off += r
            }
            pkt.clear(); pkt.putInt(seq++); pkt.putLong(SystemClock.elapsedRealtimeNanos() / 1000); pkt.put(pcm)
            runCatching { sock.send(dp) }
        }
        rec.stop(); rec.release(); sock.close(); socket = null
    }

    override fun onDestroy() {
        running = false
        projection?.stop()
        wake?.release()
    }
}
