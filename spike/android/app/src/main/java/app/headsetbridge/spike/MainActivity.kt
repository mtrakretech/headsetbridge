package app.headsetbridge.spike

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.media.projection.MediaProjectionManager
import android.os.Bundle
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.concurrent.thread

class MainActivity : Activity() {
    private lateinit var host: EditText

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO, Manifest.permission.POST_NOTIFICATIONS), 1)
        val prefs = getSharedPreferences("spike", MODE_PRIVATE)
        host = EditText(this).apply { hint = "PC IP"; setText(prefs.getString("host", "")) }
        val start = Button(this).apply { text = "Start capture" }
        val stop = Button(this).apply { text = "Stop" }
        val click = Button(this).apply { text = "Click (latency test)" }
        val info = TextView(this).apply { text = "Start capture, then play a reel. Tap Click 20x for latency." }
        setContentView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL; setPadding(48, 96, 48, 48)
            addView(host); addView(start); addView(stop); addView(click); addView(info)
        })
        start.setOnClickListener {
            prefs.edit().putString("host", host.text.toString()).apply()
            val mpm = getSystemService(MediaProjectionManager::class.java)
            @Suppress("DEPRECATION")
            startActivityForResult(mpm.createScreenCaptureIntent(), 7)
        }
        stop.setOnClickListener { stopService(Intent(this, CaptureService::class.java)) }
        click.setOnClickListener { playClick() }
    }

    @Deprecated("spike")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        if (requestCode == 7 && resultCode == RESULT_OK && data != null) {
            startForegroundService(
                Intent(this, CaptureService::class.java)
                    .putExtra("host", host.text.toString()).putExtra("data", data)
            )
        }
    }

    private fun playClick() = thread {
        val rate = 48000
        val n = rate / 200 // 5 ms click
        // 1 kHz square burst: survives the capture path (a Nyquist-rate square would be filtered out)
        val pcm = ShortArray(n * 2) { (if (((it / 2) / 24) % 2 == 0) 32000 else -32000).toShort() }
        val track = AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build()
            )
            .setAudioFormat(
                AudioFormat.Builder().setSampleRate(rate).setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                    .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).build()
            )
            .setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
            .setTransferMode(AudioTrack.MODE_STREAM)
            .setBufferSizeInBytes(pcm.size * 2 * 4)
            .build()
        track.play()
        CaptureService.sendMarker()
        track.write(pcm, 0, pcm.size)
        Thread.sleep(300)
        track.stop(); track.release()
    }
}
