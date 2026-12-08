package app.headsetbridge

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/**
 * Wakes the app after a reboot or an update. Starting the process is the point: HbApp then
 * puts back any phone volumes left at 0 by a stream that was killed (see PrivacyGuard).
 */
class RecoverReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = Unit
}
