package app.headsetbridge.core

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.Ringtone
import android.media.RingtoneManager
import android.os.Handler
import android.os.Looper
import android.os.VibrationEffect
import android.os.Vibrator

/**
 * "Find my phone" from the PC: rings the alarm sound at full alarm volume (heard even on
 * silent, as alarms are) and vibrates, until the PC stops it, the user taps Stop, or 60 s pass.
 */
object FindPhone {
    private const val CHANNEL = "find_phone"
    private const val NOTE_ID = 4207
    const val ACTION_STOP = "app.headsetbridge.FIND_STOP"
    private const val MAX_MS = 60_000L

    private var ringtone: Ringtone? = null
    private var savedVolume: Int? = null
    private val main = Handler(Looper.getMainLooper())
    private val timeout = Runnable { ctx?.let { stop(it) } }
    private var ctx: Context? = null

    /** Pure rule, tested: alarm volume to use (the stream's maximum). */
    fun loudest(max: Int): Int = max.coerceAtLeast(1)

    fun set(context: Context, on: Boolean) = main.post { if (on) start(context.applicationContext) else stop(context.applicationContext) }

    private fun start(c: Context) {
        ctx = c
        if (ringtone?.isPlaying == true) return
        val am = c.getSystemService(AudioManager::class.java)
        if (savedVolume == null) savedVolume = am.getStreamVolume(AudioManager.STREAM_ALARM)
        runCatching { am.setStreamVolume(AudioManager.STREAM_ALARM, loudest(am.getStreamMaxVolume(AudioManager.STREAM_ALARM)), 0) }
        val uri = RingtoneManager.getActualDefaultRingtoneUri(c, RingtoneManager.TYPE_ALARM)
            ?: RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE)
        ringtone = RingtoneManager.getRingtone(c, uri)?.apply {
            audioAttributes = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ALARM).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build()
            isLooping = true
            play()
        }
        c.getSystemService(Vibrator::class.java)?.vibrate(VibrationEffect.createWaveform(longArrayOf(0, 600, 400), 0))
        showNote(c)
        main.removeCallbacks(timeout)
        main.postDelayed(timeout, MAX_MS)
    }

    fun stop(c: Context) {
        main.removeCallbacks(timeout)
        ringtone?.stop()
        ringtone = null
        c.getSystemService(Vibrator::class.java)?.cancel()
        savedVolume?.let { v -> runCatching { c.getSystemService(AudioManager::class.java).setStreamVolume(AudioManager.STREAM_ALARM, v, 0) } }
        savedVolume = null
        c.getSystemService(NotificationManager::class.java)?.cancel(NOTE_ID)
    }

    private fun showNote(c: Context) {
        val nm = c.getSystemService(NotificationManager::class.java) ?: return
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "Find my phone", NotificationManager.IMPORTANCE_HIGH))
        val stop = PendingIntent.getBroadcast(c, 0, Intent(c, StopReceiver::class.java).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE)
        val n = Notification.Builder(c, CHANNEL)
            .setSmallIcon(android.R.drawable.ic_lock_idle_alarm)
            .setContentTitle("Your PC is looking for this phone")
            .setContentText("Tap Stop to silence it.")
            .setOngoing(true)
            .setContentIntent(stop)
            .addAction(Notification.Action.Builder(null, "Stop", stop).build())
            .build()
        runCatching { nm.notify(NOTE_ID, n) }
    }

    class StopReceiver : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = stop(context.applicationContext)
    }
}
