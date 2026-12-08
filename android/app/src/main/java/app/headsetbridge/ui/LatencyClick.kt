package app.headsetbridge.ui

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import app.headsetbridge.core.CoreBridge

/**
 * Keeps one low-latency AudioTrack open so each test measures the audio path,
 * not AudioTrack start-up (the spike's outliers came from creating a track per tap).
 */
class LatencyClick {
    private val rate = 48000
    // 5 ms 1 kHz square burst: survives the capture path and Opus.
    private val click = ShortArray(rate / 200 * 2) { (if (((it / 2) / 24) % 2 == 0) 32000 else -32000).toShort() }
    private val track: AudioTrack = AudioTrack.Builder()
        .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
        .setAudioFormat(AudioFormat.Builder().setSampleRate(rate).setEncoding(AudioFormat.ENCODING_PCM_16BIT).setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).build())
        .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
        .setTransferMode(AudioTrack.MODE_STREAM)
        .build()
        .also { it.play() }

    fun fire() {
        CoreBridge.sender.sendLatencyMarker()
        track.write(click, 0, click.size, AudioTrack.WRITE_NON_BLOCKING)
    }

    fun release() {
        track.stop()
        track.release()
    }
}
