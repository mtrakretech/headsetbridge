package app.headsetbridge.core

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.core.content.FileProvider
import app.headsetbridge.BuildConfig
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * Updates from GitHub releases: finds the latest release, downloads its APK, checks it
 * against the release's SHA256SUMS and hands it to Android's installer (which always asks
 * the user to confirm).
 */
object Updater {
    const val REPO = "mtrakretech/headsetbridge"
    private const val MAX_APK = 200L * 1024 * 1024

    data class Release(val version: String, val notes: String, val apkName: String, val apkUrl: String, val sumsUrl: String)

    sealed interface State {
        data object Idle : State
        data object Checking : State
        data object UpToDate : State
        data class Available(val r: Release) : State
        data class Downloading(val version: String) : State
        /** Downloaded and verified; waits for the user to tap Install. */
        data class Ready(val r: Release, val file: File) : State
        data class Failed(val message: String) : State
    }

    private val _state = MutableStateFlow<State>(State.Idle)
    val state: StateFlow<State> = _state

    val current: String get() = BuildConfig.VERSION_NAME

    /** How often a running app looks for a new release. */
    const val CHECK_EVERY_MS = 6L * 60 * 60 * 1000

    /** Nothing in progress and nothing waiting, so a new check may start. */
    fun idle(s: State): Boolean = s is State.Idle || s is State.UpToDate || s is State.Available || s is State.Failed

    /** Checking is on, nothing is busy, and the last check is old enough (or never ran). */
    fun shouldCheck(enabled: Boolean, idle: Boolean, lastMs: Long?, nowMs: Long): Boolean =
        enabled && idle && (lastMs == null || nowMs - lastMs >= CHECK_EVERY_MS)

    private var lastCheckMs: Long? = null

    /** Called every minute while the app runs: checks when due and, if allowed, downloads. */
    suspend fun tick(ctx: Context, enabled: Boolean, autoDownload: Boolean) {
        val now = System.currentTimeMillis()
        if (!shouldCheck(enabled, idle(_state.value), lastCheckMs, now)) return
        lastCheckMs = now
        check()
        // Automatic checks stay quiet without internet; "Check now" still shows the error.
        if (_state.value is State.Failed) { _state.value = State.Idle; return }
        val s = _state.value
        if (autoDownload && s is State.Available) download(ctx, s.r)
    }

    fun parse(v: String): Triple<Int, Int, Int>? {
        val p = v.trim().removePrefix("v").split(".")
        if (p.size != 3) return null
        val n = p.map { it.toIntOrNull() ?: return null }
        return Triple(n[0], n[1], n[2])
    }

    fun isNewer(latest: String, current: String): Boolean {
        val l = parse(latest) ?: return false
        val c = parse(current) ?: return false
        return compareValuesBy(l, c, { it.first }, { it.second }, { it.third }) > 0
    }

    fun trusted(url: String): Boolean {
        val rest = url.removePrefix("https://").takeIf { it != url } ?: return false
        val host = rest.substringBefore('/')
        return host == "github.com" || host == "api.github.com" || host.endsWith(".githubusercontent.com")
    }

    fun parseRelease(json: String): Release? = runCatching {
        val o = JSONObject(json)
        val assets = o.getJSONArray("assets")
        var apk: Pair<String, String>? = null
        var sums: String? = null
        for (i in 0 until assets.length()) {
            val a = assets.getJSONObject(i)
            val name = a.getString("name")
            val url = a.getString("browser_download_url")
            if (name.endsWith(".apk")) apk = name to url
            if (name == "SHA256SUMS") sums = url
        }
        Release(o.getString("tag_name").removePrefix("v"), o.optString("body"), apk!!.first, apk.second, sums!!)
    }.getOrNull()

    /**
     * Picks the newest published release that actually carries a phone app. A release can
     * ship without an APK (e.g. desktop-only), so we look through the recent list instead of
     * trusting "latest" alone. Null when no release has an APK.
     */
    fun pickRelease(listJson: String): Release? = runCatching {
        val arr = org.json.JSONArray(listJson)
        (0 until arr.length()).map { arr.getJSONObject(it) }
            .filter { !it.optBoolean("draft") && !it.optBoolean("prerelease") }
            .mapNotNull { parseRelease(it.toString()) }
            .filter { parse(it.version) != null }
            .maxWithOrNull { a, b -> if (isNewer(a.version, b.version)) 1 else if (isNewer(b.version, a.version)) -1 else 0 }
    }.getOrNull()

    fun sumFor(sums: String, name: String): String? = sums.lineSequence().mapNotNull { line ->
        val p = line.trim().split(Regex("\\s+"))
        if (p.size >= 2 && p[1].removePrefix("*") == name) p[0].lowercase() else null
    }.firstOrNull()

    private fun get(url: String, limit: Long): ByteArray {
        require(trusted(url)) { "refusing to download from $url" }
        val c = URL(url).openConnection() as HttpURLConnection
        c.setRequestProperty("User-Agent", "HeadsetBridge-updater")
        c.setRequestProperty("Accept", "application/vnd.github+json")
        c.connectTimeout = 15_000
        c.readTimeout = 30_000
        try {
            if (c.responseCode == 404) error("no release published yet")
            if (c.responseCode !in 200..299) error("GitHub answered ${c.responseCode}")
            c.inputStream.use { s ->
                val out = java.io.ByteArrayOutputStream()
                val buf = ByteArray(64 * 1024)
                var total = 0L
                while (true) {
                    val n = s.read(buf)
                    if (n < 0) break
                    total += n
                    if (total > limit) error("download too large")
                    out.write(buf, 0, n)
                }
                return out.toByteArray()
            }
        } finally {
            c.disconnect()
        }
    }

    suspend fun check() = withContext(Dispatchers.IO) {
        _state.value = State.Checking
        _state.value = runCatching {
            val r = pickRelease(String(get("https://api.github.com/repos/$REPO/releases?per_page=15", 4L shl 20)))
            // No release with a phone app newer than this one means there is nothing to install.
            if (r != null && isNewer(r.version, current)) State.Available(r) else State.UpToDate
        }.getOrElse { State.Failed("Couldn't check: ${it.message}") }
    }

    /** Downloads and verifies the APK. Nothing installs until the user taps Install. */
    suspend fun download(ctx: Context, r: Release) = withContext(Dispatchers.IO) {
        _state.value = State.Downloading(r.version)
        _state.value = runCatching {
            val want = sumFor(String(get(r.sumsUrl, 64 * 1024)), r.apkName) ?: error("no checksum for ${r.apkName}")
            val apk = get(r.apkUrl, MAX_APK)
            val got = MessageDigest.getInstance("SHA-256").digest(apk).joinToString("") { "%02x".format(it) }
            if (got != want) error("download is damaged (checksum mismatch)")
            val dir = File(ctx.cacheDir, "updates").apply { mkdirs() }
            val file = File(dir, "HeadsetBridge.apk").apply { writeBytes(apk) }
            notifyReady(ctx, r.version)
            State.Ready(r, file)
        }.getOrElse { State.Failed(it.message ?: "update failed") }
    }

    /** Android allows installing only after "Install unknown apps" is on for HeadsetBridge. */
    fun canInstall(ctx: Context): Boolean = ctx.packageManager.canRequestPackageInstalls()

    /** Opens the system page where the user turns on "Install unknown apps". */
    fun openInstallPermission(ctx: Context) {
        ctx.startActivity(
            Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${ctx.packageName}"))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        )
    }

    /** Hands the verified APK to Android's installer, which asks the user to confirm. */
    fun install(ctx: Context, file: File) {
        if (!canInstall(ctx)) return openInstallPermission(ctx)
        val uri = FileProvider.getUriForFile(ctx, "${ctx.packageName}.files", file)
        ctx.startActivity(
            Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.android.package-archive")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        )
    }

    private const val CHANNEL = "updates"

    private fun notifyReady(ctx: Context, version: String) {
        val nm = ctx.getSystemService(android.app.NotificationManager::class.java) ?: return
        nm.createNotificationChannel(android.app.NotificationChannel(CHANNEL, "App updates", android.app.NotificationManager.IMPORTANCE_DEFAULT))
        val open = android.app.PendingIntent.getActivity(
            ctx, 10, Intent(ctx, app.headsetbridge.MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            android.app.PendingIntent.FLAG_IMMUTABLE,
        )
        val n = android.app.Notification.Builder(ctx, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle("HeadsetBridge $version is ready")
            .setContentText("Tap to install the update.")
            .setContentIntent(open)
            .setAutoCancel(true)
            .build()
        runCatching { nm.notify(7, n) }
    }
}
