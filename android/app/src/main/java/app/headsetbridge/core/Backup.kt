package app.headsetbridge.core

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Base64
import org.json.JSONObject
import java.io.File

/**
 * Backup and restore of the phone app: settings, the paired PC, PC nicknames and this
 * phone's identity (so the PC still knows it after a reinstall), in one JSON file the user
 * saves wherever they like.
 */
object Backup {
    private const val KIND = "headsetbridge-phone-backup"
    private val PREFS = listOf("settings", "paired_pc", "pc_labels")
    private val IDENTITY = listOf("identity.der", "identity.key")

    private fun files(ctx: Context): List<Pair<String, File>> =
        PREFS.map { "prefs/$it.xml" to File(ctx.dataDir, "shared_prefs/$it.xml") } +
            IDENTITY.map { "files/$it" to File(ctx.filesDir, it) }

    /** Writes a backup to `uri` (from the system's "create document" screen). */
    fun save(ctx: Context, uri: Uri): Result<Unit> = runCatching {
        val all = JSONObject()
        for ((name, f) in files(ctx)) if (f.isFile) all.put(name, Base64.encodeToString(f.readBytes(), Base64.NO_WRAP))
        require(all.length() > 0) { "nothing to back up yet" }
        val json = JSONObject().put("kind", KIND).put("version", 1).put("files", all)
        ctx.contentResolver.openOutputStream(uri, "wt")!!.use { it.write(json.toString(2).toByteArray()) }
    }

    /** Restores from `uri`, then restarts the app so nothing in memory overwrites it. */
    fun restore(ctx: Context, uri: Uri): Result<Unit> = runCatching {
        val text = ctx.contentResolver.openInputStream(uri)!!.use { it.readBytes().toString(Charsets.UTF_8) }
        val json = runCatching { JSONObject(text) }.getOrNull()
        require(json?.optString("kind") == KIND) { "not a HeadsetBridge phone backup" }
        val all = json!!.getJSONObject("files")
        val known = files(ctx).toMap()
        // Decode everything first, so a damaged file changes nothing.
        val decoded = all.keys().asSequence().filter { it in known }.map { it to Base64.decode(all.getString(it), Base64.NO_WRAP) }.toList()
        require(decoded.isNotEmpty()) { "the backup is empty" }
        for ((name, bytes) in decoded) {
            val target = known.getValue(name)
            target.parentFile?.mkdirs()
            val tmp = File(target.parentFile, target.name + ".restore")
            tmp.writeBytes(bytes)
            check(tmp.renameTo(target)) { "couldn't write $name" }
        }
        restart(ctx)
    }

    private fun restart(ctx: Context) {
        val launch = ctx.packageManager.getLaunchIntentForPackage(ctx.packageName)!!
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
        ctx.startActivity(Intent.makeRestartActivityTask(launch.component))
        Runtime.getRuntime().exit(0)
    }
}
