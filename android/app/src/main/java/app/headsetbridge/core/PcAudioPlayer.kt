package app.headsetbridge.core

import android.content.Context
import android.media.AudioAttributes
import android.net.wifi.WifiManager
import android.os.PowerManager
import android.media.AudioFormat
import android.media.AudioTrack
import android.os.Process
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** Plays the PC's sound on the phone: pulls decoded PCM from hb-core into an AudioTrack. */
object PcAudioPlayer {
    private const val RATE = 48000
    private const val FRAMES = 480 // 10 ms
    @Volatile private var running = false
    private var thread: Thread? = null

    @Synchronized
    fun start(handle: Long, ctx: Context? = null) {
        if (running) return
        running = true
        ctx?.let { acquireLocks(it.applicationContext) }
        thread = Thread({ loop(handle) }, "hb-pc-audio").also { it.start() }
    }

    @Synchronized
    fun stop() {
        running = false
        thread?.join(500)
        thread = null
        runCatching { wifiLock?.takeIf { it.isHeld }?.release() }
        runCatching { wakeLock?.takeIf { it.isHeld }?.release() }
        wifiLock = null
        wakeLock = null
    }

    private var wifiLock: WifiManager.WifiLock? = null
    private var wakeLock: PowerManager.WakeLock? = null

    /** Without these, screen-off Wi-Fi power save delivered PC audio in bursts and it cut out. */
    private fun acquireLocks(ctx: Context) {
        runCatching {
            @Suppress("DEPRECATION")
            wifiLock = ctx.getSystemService(WifiManager::class.java)
                .createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "headsetbridge:pc-audio")
                .apply { setReferenceCounted(false); acquire() }
            wakeLock = ctx.getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "headsetbridge:pc-audio")
                .apply { setReferenceCounted(false); acquire() }
        }
    }

    val isRunning: Boolean get() = running

    private fun loop(handle: Long) {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        val bytes = FRAMES * 4
        val min = AudioTrack.getMinBufferSize(RATE, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT)
        val track = AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                    // Never capture our own playback back to the PC.
                    .setAllowedCapturePolicy(AudioAttributes.ALLOW_CAPTURE_BY_NONE)
                    .build()
            )
            .setAudioFormat(AudioFormat.Builder().setSampleRate(RATE).setEncoding(AudioFormat.ENCODING_PCM_16BIT).setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).build())
            .setBufferSizeInBytes(maxOf(min, bytes * 4))
            .setTransferMode(AudioTrack.MODE_STREAM)
            .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
            .build()
        val buf = ByteBuffer.allocateDirect(bytes).order(ByteOrder.LITTLE_ENDIAN)
        try {
            track.play()
            while (running) {
                buf.clear()
                NativeAudio.pullPcm(handle, buf, FRAMES)
                buf.position(0)
                // Blocking write paces this loop at real time.
                if (track.write(buf, bytes, AudioTrack.WRITE_BLOCKING) < 0) break
            }
        } finally {
            runCatching { track.stop() }
            track.release()
        }
    }
}
