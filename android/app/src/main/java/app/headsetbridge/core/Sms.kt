package app.headsetbridge.core

import android.Manifest
import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.telephony.SmsManager

/** Text messages the paired PC asks this phone to send (only when the user allowed it). */
object Sms {
    private const val ACTION_SENT = "app.headsetbridge.SMS_SENT"

    fun permitted(ctx: Context) = ctx.checkSelfPermission(Manifest.permission.SEND_SMS) == PackageManager.PERMISSION_GRANTED

    /** Sends `text` to `to` and calls `done` with "" when sent or the reason it wasn't. */
    fun send(ctx: Context, to: String, text: String, done: (String) -> Unit) {
        if (!CoreBridge.settings.smsFromPc.value) return done("texts from the PC are turned off on the phone")
        if (!permitted(ctx)) return done("the phone app needs the SMS permission")
        val number = to.filter { it.isDigit() || it == '+' }
        if (number.count { it.isDigit() } < 3) return done("not a phone number")
        val sms = ctx.getSystemService(SmsManager::class.java) ?: return done("this phone can't send texts")
        val parts = sms.divideMessage(text)
        val token = System.nanoTime().toString()
        var left = parts.size
        var failure: String? = null
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) {
                if (i.getStringExtra("token") != token) return
                if (resultCode != Activity.RESULT_OK && failure == null) failure = describe(resultCode)
                if (--left == 0) {
                    runCatching { ctx.unregisterReceiver(this) }
                    done(failure ?: "")
                }
            }
        }
        ctx.registerReceiver(receiver, IntentFilter(ACTION_SENT), Context.RECEIVER_NOT_EXPORTED)
        val sent = ArrayList(parts.indices.map { n ->
            PendingIntent.getBroadcast(
                ctx, (token.hashCode() + n),
                Intent(ACTION_SENT).setPackage(ctx.packageName).putExtra("token", token),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_ONE_SHOT,
            )
        })
        try {
            if (parts.size == 1) sms.sendTextMessage(number, null, text, sent[0], null)
            else sms.sendMultipartTextMessage(number, null, parts, sent, null)
        } catch (e: Exception) {
            runCatching { ctx.unregisterReceiver(receiver) }
            done(e.message ?: "couldn't send")
        }
    }

    private fun describe(code: Int) = when (code) {
        SmsManager.RESULT_ERROR_NO_SERVICE -> "no mobile service"
        SmsManager.RESULT_ERROR_RADIO_OFF -> "the phone's radio is off (airplane mode?)"
        SmsManager.RESULT_ERROR_NULL_PDU, SmsManager.RESULT_ERROR_GENERIC_FAILURE -> "the network didn't take it"
        else -> "couldn't send (code $code)"
    }
}
