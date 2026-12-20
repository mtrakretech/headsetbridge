package app.headsetbridge.core

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import app.headsetbridge.MainActivity
import app.headsetbridge.capture.CaptureService
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import uniffi.hb_core_ffi.ConnState

/**
 * Optional automatic behaviour, each with its own switch:
 * - offer to stream (a notification with a Stream button) when the PC comes into reach;
 * - stop streaming after the PC has been gone for a few minutes, to save battery.
 * Android asks for capture consent on every start, so starting can't be fully automatic.
 */
object AutoRules {
    private const val CHANNEL = "auto_rules"
    private const val OFFER_ID = 4711
    /** How long the PC may be away before streaming stops. */
    const val AWAY_MINUTES = 3

    fun start(ctx: Context, scope: CoroutineScope) {
        val s = CoreBridge.settings
        // Offer to stream once per connection.
        scope.launch {
            combine(CoreBridge.state, CoreBridge.streaming, s.offerStream) { st, streaming, on -> on && !streaming && st is ConnState.Connected }
                .distinctUntilChanged()
                .collect { offer -> if (offer) showOffer(ctx) else cancelOffer(ctx) }
        }
        // Stop after the PC has been away a while.
        scope.launch {
            var timer: Job? = null
            combine(CoreBridge.state, CoreBridge.streaming, s.stopWhenAway) { st, streaming, on -> on && streaming && st !is ConnState.Connected }
                .distinctUntilChanged()
                .collect { away ->
                    timer?.cancel()
                    if (away) timer = scope.launch {
                        delay(AWAY_MINUTES * 60_000L)
                        CaptureService.stop(ctx)
                    }
                }
        }
    }

    private fun showOffer(ctx: Context) {
        val nm = ctx.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "Offer to stream", NotificationManager.IMPORTANCE_DEFAULT))
        val start = PendingIntent.getActivity(
            ctx, 7,
            Intent(ctx, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                .putExtra(MainActivity.EXTRA_START_STREAMING, true),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val pc = CoreBridge.pcName.value ?: "your PC"
        val n = Notification.Builder(ctx, CHANNEL)
            .setSmallIcon(app.headsetbridge.R.drawable.ic_headphones)
            .setContentTitle("$pc is in reach")
            .setContentText("Tap to play this phone's sound on the PC")
            .setContentIntent(start)
            .addAction(Notification.Action.Builder(null, "Stream", start).build())
            .setAutoCancel(true)
            .setOnlyAlertOnce(true)
            .build()
        runCatching { nm.notify(OFFER_ID, n) }
    }

    private fun cancelOffer(ctx: Context) {
        ctx.getSystemService(NotificationManager::class.java).cancel(OFFER_ID)
    }
}
