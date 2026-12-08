package app.headsetbridge.core

import android.app.NotificationManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.provider.Settings
import app.headsetbridge.notify.NotifyListener

/** Special accesses the user grants in system settings. */
object Perms {
    /** Notification access: forward notifications/calls and see what the phone plays. */
    fun notificationAccess(ctx: Context): Boolean =
        ctx.getSystemService(NotificationManager::class.java).isNotificationListenerAccessGranted(ComponentName(ctx, NotifyListener::class.java))

    /** Do Not Disturb access: lets "silence everything" turn the ringtone down to 0. */
    fun dndAccess(ctx: Context): Boolean = ctx.getSystemService(NotificationManager::class.java).isNotificationPolicyAccessGranted

    fun openNotificationAccess(ctx: Context) =
        ctx.startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))

    fun openDndAccess(ctx: Context) =
        ctx.startActivity(Intent(Settings.ACTION_NOTIFICATION_POLICY_ACCESS_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}
