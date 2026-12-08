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
