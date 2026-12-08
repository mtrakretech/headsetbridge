package app.headsetbridge.capture

import android.annotation.SuppressLint
import android.app.PendingIntent
import android.content.Intent
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import app.headsetbridge.MainActivity
import app.headsetbridge.core.CoreBridge
import uniffi.hb_core_ffi.ConnState

/** Quick Settings tile: one tap to start or stop streaming to the PC. */
class StreamTileService : TileService() {
    override fun onStartListening() {
        update()
    }

    @SuppressLint("StartActivityAndCollapseDeprecated") // the Intent overload is the only one below Android 14
    override fun onClick() {
        if (CoreBridge.streaming.value) {
            CaptureService.stop(this)
            qsTile?.apply { state = Tile.STATE_INACTIVE; updateTile() }
            return
        }
        // Starting needs Android's capture consent, which only an activity can ask for.
        val intent = Intent(this, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .putExtra(MainActivity.EXTRA_START_STREAMING, true)
        if (Build.VERSION.SDK_INT >= 34) {
            startActivityAndCollapse(PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
        } else {
            @Suppress("DEPRECATION")
            startActivityAndCollapse(intent)
        }
    }

    private fun update() {
        val tile = qsTile ?: return
        val streaming = CoreBridge.streaming.value
        tile.state = if (streaming) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
        if (Build.VERSION.SDK_INT >= 29) {
            tile.subtitle = when {
                streaming -> "Playing on PC"
                CoreBridge.state.value is ConnState.Connected -> "Ready"
                else -> "Not connected"
            }
        }
        tile.updateTile()
    }
}
