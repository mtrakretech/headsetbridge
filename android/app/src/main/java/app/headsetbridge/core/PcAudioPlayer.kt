package app.headsetbridge.core

import android.media.AudioAttributes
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
    fun start(handle: Long) {
        if (running) return
        running = true
        thread = Thread({ loop(handle) }, "hb-pc-audio").also { it.start() }
    }

    @Synchronized
    fun stop() {
        running = false
        thread?.join(500)
        thread = null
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
