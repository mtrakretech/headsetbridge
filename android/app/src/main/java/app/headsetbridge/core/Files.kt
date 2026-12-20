package app.headsetbridge.core

import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.widget.Toast
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import java.io.File

/** One file transfer with the PC, as the app lists it. */
data class FileTransfer(
    val id: ULong,
    val outgoing: Boolean,
    val name: String,
    val done: Long,
    val size: Long,
    /** Set when an incoming file was saved (a content URI in Downloads). */
    val savedUri: Uri? = null,
    val error: String? = null,
) {
    val active get() = savedUri == null && error == null && !(outgoing && size > 0 && done >= size)
}

/** File transfers with the PC: incoming files go to Downloads/HeadsetBridge. */
object Files {
    private const val CHANNEL = "files"
    private const val KEEP = 30
    private val _list = MutableStateFlow<List<FileTransfer>>(emptyList())
    val list: StateFlow<List<FileTransfer>> = _list

    /** From the core (any thread). */
    fun onEvent(ctx: Context, id: ULong, outgoing: Boolean, name: String, done: ULong, size: ULong, savedPath: String?, error: String?) {
        // Clipboard images ride on file transfers but never show as files.
        if (name.startsWith(ClipHistory.IMAGE_PREFIX)) {
            if (!outgoing && savedPath != null) CoreBridge.onClipImage(File(savedPath))
            return
        }
        var t = FileTransfer(id, outgoing, name, done.toLong(), size.toLong(), error = error)
        val old = _list.value.firstOrNull { it.id == id }
        if (old != null && t.size == 0L) t = t.copy(size = old.size, done = old.done)
        if (savedPath != null) {
            val uri = runCatching { moveToDownloads(ctx, File(savedPath), name) }.getOrNull()
            t = if (uri != null) t.copy(savedUri = uri) else t.copy(error = "couldn't save to Downloads")
            if (uri != null) notifySaved(ctx, name, uri)
        }
        upsert(t)
    }

    private fun upsert(t: FileTransfer) {
        val l = _list.value.toMutableList()
        val i = l.indexOfFirst { it.id == t.id }
        if (i >= 0) l[i] = t else l.add(0, t)
        _list.value = l.take(KEEP)
    }

    fun clearFinished() { _list.value = _list.value.filter { it.active } }

    /** Copies each picked or shared file and sends it to the PC. */
    fun send(ctx: Context, uris: List<Uri>) {
        val dir = File(ctx.cacheDir, "outgoing").apply { mkdirs() }
        for (uri in uris) {
            val name = displayName(ctx, uri) ?: "file"
            val copy = File(dir, "${System.nanoTime()}-${name.replace('/', '_')}")
            val ok = runCatching {
                ctx.contentResolver.openInputStream(uri)!!.use { inp -> copy.outputStream().use { inp.copyTo(it) } }
            }.isSuccess
            if (!ok) {
                Toast.makeText(ctx, "Couldn't read $name", Toast.LENGTH_SHORT).show()
                continue
            }
            CoreBridge.sendFile(copy.absolutePath, name)
        }
    }

    private fun displayName(ctx: Context, uri: Uri): String? =
        runCatching {
            ctx.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        }.getOrNull() ?: uri.lastPathSegment?.substringAfterLast('/')

    /** Moves a received file into Downloads/HeadsetBridge (no storage permission needed). */
    private fun moveToDownloads(ctx: Context, src: File, name: String): Uri {
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, name)
            put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/HeadsetBridge")
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val r = ctx.contentResolver
        val uri = r.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: error("insert failed")
        try {
            r.openOutputStream(uri)!!.use { out -> src.inputStream().use { it.copyTo(out) } }
            r.update(uri, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
        } catch (e: Exception) {
            r.delete(uri, null, null)
            throw e
        } finally {
            src.delete()
        }
        return uri
    }

    private fun notifySaved(ctx: Context, name: String, uri: Uri) {
        val nm = ctx.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel(CHANNEL, "Files from PC", NotificationManager.IMPORTANCE_DEFAULT))
        val mime = ctx.contentResolver.getType(uri) ?: "*/*"
        val open = Intent(Intent.ACTION_VIEW).setDataAndType(uri, mime).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        val pi = PendingIntent.getActivity(ctx, name.hashCode(), Intent.createChooser(open, name).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), PendingIntent.FLAG_IMMUTABLE)
        val n = Notification.Builder(ctx, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle("$name from PC")
            .setContentText("Saved in Downloads/HeadsetBridge")
            .setContentIntent(pi)
            .setAutoCancel(true)
            .build()
        runCatching { nm.notify(name.hashCode(), n) }
    }
}

/** "Share → HeadsetBridge": sends the shared files to the PC and closes. */
class ShareToPcActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        CoreBridge.init(applicationContext)
        val uris = buildList {
            if (intent.action == Intent.ACTION_SEND_MULTIPLE) {
                @Suppress("DEPRECATION")
                intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)?.let { addAll(it) }
            } else {
                @Suppress("DEPRECATION")
                (intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))?.let { add(it) }
            }
        }
        if (!CoreBridge.settings.fileSharing.value) {
            Toast.makeText(this, "File sharing is off in HeadsetBridge settings", Toast.LENGTH_SHORT).show()
        } else if (uris.isEmpty()) {
            Toast.makeText(this, "Nothing to send", Toast.LENGTH_SHORT).show()
        } else if (!CoreBridge.isConnected()) {
            Toast.makeText(this, "Not connected to your PC", Toast.LENGTH_SHORT).show()
        } else {
            Files.send(this, uris)
            Toast.makeText(this, if (uris.size == 1) "Sending to PC…" else "Sending ${uris.size} files to PC…", Toast.LENGTH_SHORT).show()
        }
        finish()
    }
}
