package app.headsetbridge.core

import android.app.Notification
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NotificationFilterTest {
    private fun info(
        pkg: String = "com.chat",
        ongoing: Boolean = false,
        category: String? = Notification.CATEGORY_MESSAGE,
        summary: Boolean = false,
        title: String = "Ana",
        text: String = "hi",
    ) = NotificationFilter.Info(pkg, "app.headsetbridge", ongoing, category, summary, title, text)

    @Test
    fun forwardsAnOrdinaryMessage() = assertTrue(NotificationFilter.shouldForward(info()))

    @Test
    fun skipsOwnNotifications() = assertFalse(NotificationFilter.shouldForward(info(pkg = "app.headsetbridge")))

    @Test
    fun skipsOngoingButNotCalls() {
        assertFalse(NotificationFilter.shouldForward(info(ongoing = true, category = Notification.CATEGORY_SERVICE)))
        assertTrue(NotificationFilter.shouldForward(info(ongoing = true, category = Notification.CATEGORY_CALL)))
    }

    @Test
    fun skipsGroupSummariesMediaAndEmpty() {
        assertFalse(NotificationFilter.shouldForward(info(summary = true)))
        assertFalse(NotificationFilter.shouldForward(info(category = Notification.CATEGORY_TRANSPORT)))
        assertFalse(NotificationFilter.shouldForward(info(title = "", text = "")))
    }

    @Test
    fun callDetection() {
        assertTrue(NotificationFilter.isCall(Notification.CATEGORY_CALL))
        assertFalse(NotificationFilter.isCall(Notification.CATEGORY_MESSAGE))
    }

    @Test
    fun onlyIncomingCallsRing() {
        val call = Notification.CATEGORY_CALL
        assertTrue(NotificationFilter.isIncomingCall(call, NotificationFilter.CALL_TYPE_INCOMING, hasFullScreen = false))
        assertFalse("answered call", NotificationFilter.isIncomingCall(call, NotificationFilter.CALL_TYPE_ONGOING, hasFullScreen = true))
        assertTrue("older dialers: full-screen intent means ringing", NotificationFilter.isIncomingCall(call, 0, hasFullScreen = true))
        assertFalse(NotificationFilter.isIncomingCall(call, 0, hasFullScreen = false))
        assertFalse(NotificationFilter.isIncomingCall(Notification.CATEGORY_MESSAGE, NotificationFilter.CALL_TYPE_INCOMING, hasFullScreen = true))
    }

    @Test
    fun silentUpdatesAreNotForwardedAgain() {
        assertTrue(NotificationFilter.isSilentUpdate(alreadyForwarded = true, onlyAlertOnce = true))
        assertFalse("first post always goes", NotificationFilter.isSilentUpdate(alreadyForwarded = false, onlyAlertOnce = true))
        assertFalse(NotificationFilter.isSilentUpdate(alreadyForwarded = true, onlyAlertOnce = false))
    }
}
