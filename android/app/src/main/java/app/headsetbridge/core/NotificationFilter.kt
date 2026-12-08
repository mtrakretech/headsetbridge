package app.headsetbridge.core

import android.app.Notification

/** Which phone notifications are worth sending to the PC. */
object NotificationFilter {
    data class Info(
        val pkg: String,
        val ownPkg: String,
        val ongoing: Boolean,
        val category: String?,
        val groupSummary: Boolean,
        val title: String,
        val text: String,
    )

    fun isCall(category: String?) = category == Notification.CATEGORY_CALL

    // Notification.EXTRA_CALL_TYPE values (API 31); 0 = not given (older dialers).
    const val CALL_TYPE_INCOMING = 1
    const val CALL_TYPE_ONGOING = 2
    const val EXTRA_CALL_TYPE = "android.callType"

    /**
     * A call that is ringing now, as opposed to one in progress. Answering usually re-posts the
     * same notification as an ongoing call; that must stop the ring on the PC.
     */
    fun isIncomingCall(category: String?, callType: Int, hasFullScreen: Boolean): Boolean = when {
        !isCall(category) -> false
        callType == CALL_TYPE_INCOMING -> true
        callType != 0 -> false
        else -> hasFullScreen
    }

    /** An update the app itself marked "alert only once": no new chime on the PC. */
    fun isSilentUpdate(alreadyForwarded: Boolean, onlyAlertOnce: Boolean) = alreadyForwarded && onlyAlertOnce

    fun shouldForward(i: Info): Boolean = when {
        i.pkg == i.ownPkg -> false
        i.groupSummary -> false
        // Media players already reach the PC as audio (and as "now playing").
        i.category == Notification.CATEGORY_TRANSPORT -> false
        // Ongoing = downloads, timers, services; an incoming call is ongoing too but matters.
        i.ongoing && !isCall(i.category) -> false
        i.title.isBlank() && i.text.isBlank() -> false
        else -> true
    }
}
