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
}
