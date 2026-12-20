package app.headsetbridge.capture

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.widget.RemoteViews
import app.headsetbridge.MainActivity
import app.headsetbridge.R
import app.headsetbridge.core.CoreBridge
import uniffi.hb_core_ffi.ConnState

/** Home-screen widget: shows the PC link and starts or stops streaming. */
class StreamWidget : AppWidgetProvider() {
    companion object {
        private const val ACTION_TOGGLE = "app.headsetbridge.WIDGET_TOGGLE"

        /** Redraws every placed widget (called when the link or streaming changes). */
        fun refresh(ctx: Context) {
            val mgr = AppWidgetManager.getInstance(ctx)
            val ids = mgr.getAppWidgetIds(ComponentName(ctx, StreamWidget::class.java))
            if (ids.isNotEmpty()) mgr.updateAppWidget(ids, views(ctx))
        }

        private fun views(ctx: Context): RemoteViews {
            val streaming = CoreBridge.streaming.value
            val state = CoreBridge.state.value
            val pc = CoreBridge.pcName.value ?: "your PC"
            val status = when {
                streaming -> "Playing on $pc"
                state is ConnState.Connected -> "Ready · $pc"
                state is ConnState.Connecting || state is ConnState.AwaitingApproval -> "Connecting…"
                else -> "Not connected"
            }
            val toggle = PendingIntent.getBroadcast(
                ctx, 0, Intent(ctx, StreamWidget::class.java).setAction(ACTION_TOGGLE),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            val open = PendingIntent.getActivity(ctx, 1, Intent(ctx, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
            return RemoteViews(ctx.packageName, R.layout.widget_stream).apply {
                setTextViewText(R.id.widget_status, status)
                setTextViewText(R.id.widget_button, if (streaming) "Stop" else "Start")
                setOnClickPendingIntent(R.id.widget_button, toggle)
                setOnClickPendingIntent(R.id.widget_root, open)
            }
        }
    }

    override fun onUpdate(ctx: Context, mgr: AppWidgetManager, ids: IntArray) {
        CoreBridge.init(ctx.applicationContext)
        mgr.updateAppWidget(ids, views(ctx))
    }

    override fun onReceive(ctx: Context, intent: Intent) {
        super.onReceive(ctx, intent)
        if (intent.action != ACTION_TOGGLE) return
        CoreBridge.init(ctx.applicationContext)
        if (CoreBridge.streaming.value) {
            CaptureService.stop(ctx)
        } else {
            // Starting needs Android's capture consent, which only an activity can ask for.
            ctx.startActivity(
                Intent(ctx, MainActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                    .putExtra(MainActivity.EXTRA_START_STREAMING, true),
            )
        }
    }
}
