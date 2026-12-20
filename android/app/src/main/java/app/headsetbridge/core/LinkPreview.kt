package app.headsetbridge.core

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.net.HttpURLConnection
import java.net.URL

/** Title and picture of a web page (Open Graph), fetched once and kept in memory. */
object LinkPreview {
    data class Info(val title: String?, val image: Bitmap?)
    private val cache = HashMap<String, Info>()

    suspend fun get(url: String): Info = cache[url] ?: withContext(Dispatchers.IO) {
        val info = runCatching {
            val html = open(url).use { s -> val buf = java.io.ByteArrayOutputStream(); val b = ByteArray(16384); while (buf.size() < 256 * 1024) { val n = s.read(b); if (n < 0) break; buf.write(b, 0, n) }; buf.toString("UTF-8") }
            val title = meta(html, "og:title") ?: Regex("<title[^>]*>([^<]{1,200})</title>", RegexOption.IGNORE_CASE).find(html)?.groupValues?.get(1)?.trim()
            val img = meta(html, "og:image")?.let { URL(URL(url), it).toString() }
            val bmp = img?.let { u -> runCatching { open(u).use { s -> BitmapFactory.decodeStream(s) } }.getOrNull() }
            Info(title?.let(::unescape), bmp?.let(::shrink))
        }.getOrDefault(Info(null, null))
        synchronized(cache) { cache[url] = info }
        info
    }

    private fun open(u: String) = (URL(u).openConnection() as HttpURLConnection).run {
        connectTimeout = 6000; readTimeout = 8000; instanceFollowRedirects = true
        setRequestProperty("User-Agent", "Mozilla/5.0 (Linux; Android) HeadsetBridge")
        inputStream
    }

    internal fun meta(html: String, prop: String): String? {
        val a = Regex("""<meta[^>]+(?:property|name)=["']$prop["'][^>]*content=["']([^"']+)""", RegexOption.IGNORE_CASE).find(html)
        val b = Regex("""<meta[^>]+content=["']([^"']+)["'][^>]*(?:property|name)=["']$prop["']""", RegexOption.IGNORE_CASE).find(html)
        return (a ?: b)?.groupValues?.get(1)
    }

    private fun unescape(s: String) = s.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">")

    private fun shrink(b: Bitmap): Bitmap {
        val s = 640f / maxOf(b.width, b.height)
        return if (s < 1f) Bitmap.createScaledBitmap(b, (b.width * s).toInt(), (b.height * s).toInt(), true) else b
    }
}
