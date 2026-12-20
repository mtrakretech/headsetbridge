package app.headsetbridge.notify

import android.app.Notification
import android.content.ComponentName
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import app.headsetbridge.core.CoreBridge
import app.headsetbridge.core.NotificationFilter

/**
 * Forwards phone notifications and incoming calls to the PC, and reports what the phone's
 * media player shows. Runs only after the user grants Notification access.
 */
class NotifyListener : NotificationListenerService() {
    private val forwarded = HashSet<String>()
    /** Reply actions (with their text field) of forwarded notifications, by key. */
    private val replies = HashMap<String, Notification.Action>()
    private val actions = object : CoreBridge.NotifyActions {
        override fun dismiss(id: String) {
            runCatching { cancelNotification(id) }
        }

        override fun reply(id: String, text: String) {
            val action = replies[id] ?: return
            val inputs = action.remoteInputs ?: return
            val intent = android.content.Intent()
            val results = android.os.Bundle()
            for (input in inputs) results.putCharSequence(input.resultKey, text)
            android.app.RemoteInput.addResultsToIntent(inputs, intent, results)
            runCatching { action.actionIntent.send(this@NotifyListener, 0, intent) }
                .onFailure { android.util.Log.w(TAG, "reply failed: $it") }
        }
    }
    private var sessions: MediaSessionManager? = null
    private var controller: MediaController? = null
    private val sessionsChanged = MediaSessionManager.OnActiveSessionsChangedListener { list -> follow(list) }
    private val controllerCallback = object : MediaController.Callback() {
        override fun onMetadataChanged(metadata: MediaMetadata?) = report()
        override fun onPlaybackStateChanged(state: PlaybackState?) {
            // A different session may have started playing: re-pick.
            follow(sessions?.getActiveSessions(component()))
        }
    }

    private companion object {
        const val TAG = "HbNotify"
    }

    private fun component() = ComponentName(this, NotifyListener::class.java)

    override fun onListenerConnected() {
        CoreBridge.init(this)
        CoreBridge.notifyActions = actions
        sessions = getSystemService(MediaSessionManager::class.java)
        runCatching {
            sessions?.addOnActiveSessionsChangedListener(sessionsChanged, component())
            follow(sessions?.getActiveSessions(component()))
        }
    }

    override fun onListenerDisconnected() {
        if (CoreBridge.notifyActions === actions) CoreBridge.notifyActions = null
        runCatching { sessions?.removeOnActiveSessionsChangedListener(sessionsChanged) }
        controller?.unregisterCallback(controllerCallback)
        controller = null
    }

    override fun onNotificationPosted(sbn: StatusBarNotification) {
        if (!CoreBridge.settings.forwardNotifications.value) return
        val n = sbn.notification
        val title = n.extras.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty()
        val text = (n.extras.getCharSequence(Notification.EXTRA_BIG_TEXT) ?: n.extras.getCharSequence(Notification.EXTRA_TEXT))?.toString().orEmpty()
        val info = NotificationFilter.Info(
            pkg = sbn.packageName,
            ownPkg = packageName,
            ongoing = sbn.isOngoing,
            category = n.category,
            groupSummary = n.flags and Notification.FLAG_GROUP_SUMMARY != 0,
            title = title,
            text = text,
        )
        if (NotificationFilter.isCall(n.category)) {
            val incoming = NotificationFilter.isIncomingCall(n.category, n.extras.getInt(NotificationFilter.EXTRA_CALL_TYPE, 0), n.fullScreenIntent != null)
            if (!incoming) {
                // Answered or outgoing: the PC stops ringing and drops the alert.
                if (forwarded.remove(sbn.key)) CoreBridge.notifyRemoved(sbn.key)
                return
            }
        }
        if (!NotificationFilter.shouldForward(info)) {
            android.util.Log.d(TAG, "skip ${sbn.packageName}: filtered")
            return
        }
        val onlyOnce = n.flags and Notification.FLAG_ONLY_ALERT_ONCE != 0
        if (NotificationFilter.isSilentUpdate(sbn.key in forwarded, onlyOnce)) return
        forwarded += sbn.key
        android.util.Log.i(TAG, "forward ${sbn.packageName} (${title.length}+${text.length} chars)")
        val reply = n.actions?.firstOrNull { a -> a.remoteInputs?.any { it.allowFreeFormInput } == true }
        if (reply != null) replies[sbn.key] = reply else replies.remove(sbn.key)
        CoreBridge.notify(sbn.key, appLabel(sbn.packageName), title, text, NotificationFilter.isCall(n.category), canReply = reply != null)
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification) {
        replies.remove(sbn.key)
        if (forwarded.remove(sbn.key)) CoreBridge.notifyRemoved(sbn.key)
    }

    private fun appLabel(pkg: String): String = runCatching {
        packageManager.getApplicationLabel(packageManager.getApplicationInfo(pkg, 0)).toString()
    }.getOrDefault(pkg)

    /** Follows the session that is playing (else the most recent one). */
    private fun follow(list: List<MediaController>?) {
        val pick = list?.firstOrNull { it.playbackState?.state == PlaybackState.STATE_PLAYING } ?: list?.firstOrNull()
        if (pick?.sessionToken != controller?.sessionToken) {
            controller?.unregisterCallback(controllerCallback)
            controller = pick
            pick?.registerCallback(controllerCallback)
        }
        report()
    }

    private fun report() {
        val c = controller
        if (c == null) {
            CoreBridge.reportNowPlaying("", "", "", false)
            return
        }
        val md = c.metadata
        CoreBridge.reportNowPlaying(
            appLabel(c.packageName),
            md?.getString(MediaMetadata.METADATA_KEY_TITLE).orEmpty(),
            (md?.getString(MediaMetadata.METADATA_KEY_ARTIST) ?: md?.getString(MediaMetadata.METADATA_KEY_ALBUM_ARTIST)).orEmpty(),
            c.playbackState?.state == PlaybackState.STATE_PLAYING,
        )
    }
}
