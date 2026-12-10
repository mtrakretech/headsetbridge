package app.headsetbridge.core

import android.Manifest
import android.app.NotificationManager
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.PowerManager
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

/** One line of the permissions checklist. */
data class PermItem(val title: String, val why: String, val granted: Boolean, val grant: (Context) -> Unit)

/** Everything the app asks for, in the order a new user should allow it. */
fun Perms.checklist(ctx: Context): List<PermItem> {
    val pkg = Uri.parse("package:${ctx.packageName}")
    val appSettings: (Context) -> Unit = { c ->
        c.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, pkg).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
    fun has(p: String) = ctx.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED
    val pm = ctx.getSystemService(PowerManager::class.java)
    return buildList {
        add(PermItem("Microphone", "Android needs it to send your phone's sound to the PC.", has(Manifest.permission.RECORD_AUDIO), appSettings))
        if (Build.VERSION.SDK_INT >= 33) {
            add(PermItem("Notifications", "Shows streaming status and update alerts.", has(Manifest.permission.POST_NOTIFICATIONS), appSettings))
        }
        add(PermItem("Notification access", "Sends messages and calls to the PC, which chimes in your headset.", notificationAccess(ctx)) { openNotificationAccess(it) })
        add(PermItem("Do Not Disturb access", "Lets the phone stay quiet so notification sounds play on the PC.", dndAccess(ctx)) { openDndAccess(it) })
        add(
            PermItem("Run in background", "Keeps the connection alive with the screen off.", pm.isIgnoringBatteryOptimizations(ctx.packageName)) {
                it.startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, pkg).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            },
        )
        add(PermItem("Install updates", "Lets HeadsetBridge install its own updates (you still confirm each one).", ctx.packageManager.canRequestPackageInstalls()) { Updater.openInstallPermission(it) })
    }
}
