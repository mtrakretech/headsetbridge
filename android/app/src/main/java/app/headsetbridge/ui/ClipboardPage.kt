package app.headsetbridge.ui

import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Matrix
import android.graphics.Paint
import android.net.Uri
import android.text.format.DateUtils
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.headsetbridge.core.Clip
import app.headsetbridge.core.ClipHistory
import app.headsetbridge.core.LinkPreview
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Whether the full-screen clipboard manager is showing. */
object ClipUi { val open = MutableStateFlow(false) }

private enum class Filter(val label: String) { All("All"), Text("Text"), Links("Links"), Images("Images"), Pinned("Pinned") }

/** Full-screen clipboard manager: search, filters, swipe right to pin, swipe left to delete, tap for details. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ClipboardScreen() {
    val ctx = LocalContext.current
    val all by ClipHistory.items.collectAsStateWithLifecycle()
    var q by rememberSaveable { mutableStateOf("") }
    var filter by rememberSaveable { mutableStateOf(Filter.All) }
    var openId by rememberSaveable { mutableStateOf<Long?>(null) }
    val snack = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    BackHandler { ClipUi.open.value = false }

    val shown = ClipHistory.sorted(all).filter { c ->
        (q.isBlank() || c.text.contains(q, true)) && when (filter) {
            Filter.All -> true
            Filter.Text -> !c.isImage && c.link == null
            Filter.Links -> c.link != null
            Filter.Images -> c.isImage
            Filter.Pinned -> c.pinned
        }
    }
    fun delete(c: Clip) {
        // Keep the picture until the undo window passes.
        val backup = c.image?.let { p -> java.io.File(p).readBytes() }
        ClipHistory.remove(c.id)
        scope.launch {
            if (snack.showSnackbar("Deleted", "Undo", withDismissAction = false) == SnackbarResult.ActionPerformed) {
                if (backup != null) java.io.File(c.image!!).writeBytes(backup)
                ClipHistory.restore(c)
            }
        }
    }

    Scaffold(containerColor = Hb.Bg, snackbarHost = { SnackbarHost(snack) }) { inner ->
        Column(Modifier.padding(inner).safeDrawingPadding().fillMaxSize()) {
            Row(Modifier.fillMaxWidth().padding(start = 8.dp, end = 12.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = { ClipUi.open.value = false }) { Text("‹", style = MaterialTheme.typography.headlineMedium, color = Hb.Accent1) }
                Column(Modifier.weight(1f)) {
                    Text("Clipboard", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                    Text("${all.size} items · ${all.count { it.pinned }} pinned", style = MaterialTheme.typography.bodySmall, color = Hb.Muted)
                }
                TextButton(onClick = { ClipHistory.clearUnpinned() }, enabled = all.any { !it.pinned }) { Text("Clear", color = Hb.Danger) }
            }
            OutlinedTextField(q, { q = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp), placeholder = { Text("Search") }, singleLine = true, shape = RoundedCornerShape(Hb.radius * 2))
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Filter.entries.forEach { f ->
                    val on = f == filter
                    Box(
                        Modifier.clip(CircleShape).background(if (on) Hb.Accent1 else Hb.SurfaceHi).clickable { filter = f }.padding(horizontal = 14.dp, vertical = 7.dp),
                    ) { Text(f.label, color = if (on) Hb.OnAccent else Hb.Text, style = MaterialTheme.typography.labelLarge) }
                }
            }
            if (shown.isEmpty()) {
                Text(
                    if (all.isEmpty()) "Nothing yet. Text and pictures copied on the PC appear here, and what you copy on the phone is picked up when you open HeadsetBridge." else "Nothing matches.",
                    color = Hb.Muted, modifier = Modifier.padding(24.dp),
                )
            }
            Text("Swipe right to pin · left to delete · tap to open", style = MaterialTheme.typography.labelSmall, color = Hb.Muted, modifier = Modifier.padding(horizontal = 20.dp))
            LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                items(shown, key = { it.id }) { c -> androidx.compose.runtime.key(c.pinned) {
                    val state = rememberSwipeToDismissBoxState()
                    SwipeToDismissBox(
                        state,
                        onDismiss = { v ->
                            if (v == SwipeToDismissBoxValue.StartToEnd) {
                                ClipHistory.togglePin(c.id)
                            } else if (v == SwipeToDismissBoxValue.EndToStart) {
                                delete(c)
                            }
                        },
                        modifier = Modifier.animateItem(),
                        backgroundContent = {
                            val pin = state.dismissDirection == SwipeToDismissBoxValue.StartToEnd
                            Box(
                                Modifier.fillMaxSize().clip(RoundedCornerShape(Hb.radius * 1.4f)).background(if (pin) Hb.Accent1.copy(alpha = 0.25f) else Hb.Danger.copy(alpha = 0.25f)).padding(horizontal = 24.dp),
                                contentAlignment = if (pin) Alignment.CenterStart else Alignment.CenterEnd,
                            ) { Text(if (pin) (if (c.pinned) "Unpin" else "Pin") else "Delete", color = if (pin) Hb.Accent1 else Hb.Danger, fontWeight = FontWeight.Bold) }
                        },
                    ) {
                        ClipCard(c, onClick = { openId = c.id }, onCopy = { ClipHistory.copy(ctx, c); Toast.makeText(ctx, "Copied", Toast.LENGTH_SHORT).show() })
                    }
                } }
            }
        }
    }
    val open = all.firstOrNull { it.id == openId }
    if (open != null) ClipSheet(open, onClose = { openId = null }, onDelete = { openId = null; delete(open) })
}

@Composable
private fun ClipCard(c: Clip, onClick: () -> Unit, onCopy: () -> Unit) {
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Hb.radius * 1.4f)).background(Hb.Surface)
            .border(1.dp, if (c.pinned) Hb.Accent1.copy(alpha = 0.6f) else Hb.Outline, RoundedCornerShape(Hb.radius * 1.4f))
            .clickable(onClick = onClick).padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        when {
            c.isImage -> ClipImage(c, Modifier.fillMaxWidth().heightIn(max = 180.dp).clip(RoundedCornerShape(Hb.radius)))
            c.link != null -> LinkCard(c.link!!, c.text)
            else -> Text(c.text, style = MaterialTheme.typography.bodyMedium, maxLines = 4, overflow = TextOverflow.Ellipsis)
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                (if (c.pinned) "📌 " else "") + (if (c.fromPc) "PC" else "Phone") + " · " + DateUtils.getRelativeTimeSpanString(c.time, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS),
                style = MaterialTheme.typography.labelSmall, color = Hb.Muted, maxLines = 1, modifier = Modifier.weight(1f),
            )
            FilledTonalButton(onClick = onCopy, contentPadding = PaddingValues(horizontal = 14.dp, vertical = 0.dp)) { Text("Copy", maxLines = 1) }
        }
    }
}

@Composable
private fun ClipImage(c: Clip, modifier: Modifier) {
    val ver by ClipHistory.version.collectAsStateWithLifecycle()
    val bmp by produceState<Bitmap?>(null, c.image, ver) { value = withContext(Dispatchers.IO) { ClipHistory.decode(c.image!!, 1200) } }
    bmp?.let { Image(it.asImageBitmap(), "Copied picture", modifier.background(Hb.SurfaceHi), contentScale = ContentScale.Fit) }
        ?: Box(modifier.fillMaxWidth().heightIn(min = 80.dp).background(Hb.SurfaceHi))
}

@Composable
private fun LinkCard(url: String, text: String) {
    val info by produceState<LinkPreview.Info?>(null, url) { value = LinkPreview.get(url) }
    val host = remember(url) { runCatching { Uri.parse(url).host }.getOrNull() ?: url }
    Row(verticalAlignment = Alignment.CenterVertically) {
        info?.image?.let {
            Image(it.asImageBitmap(), null, Modifier.size(64.dp).clip(RoundedCornerShape(Hb.radius)), contentScale = ContentScale.Crop)
            Spacer(Modifier.width(12.dp))
        }
        Column(Modifier.weight(1f)) {
            Text(info?.title ?: host, style = MaterialTheme.typography.titleSmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(host, style = MaterialTheme.typography.labelSmall, color = Hb.Accent1, maxLines = 1)
            if (text.trim() != url) Text(text, style = MaterialTheme.typography.bodySmall, color = Hb.Muted, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** Details: full preview, edit, and every action. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ClipSheet(c: Clip, onClose: () -> Unit, onDelete: () -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var draft by remember(c.id) { mutableStateOf(c.text) }
    ModalBottomSheet(onDismissRequest = onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = Hb.Surface) {
        Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 28.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            if (c.isImage) {
                ClipImage(c, Modifier.fillMaxWidth().heightIn(max = 420.dp).clip(RoundedCornerShape(Hb.radius)))
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    for ((label, op) in listOf<Pair<String, (Bitmap) -> Bitmap>>("Rotate" to ::rotate, "Mirror" to ::mirror, "Grey" to ::grey)) {
                        OutlinedButton(onClick = {
                            scope.launch(Dispatchers.IO) { ClipHistory.decode(c.image!!, 4096)?.let { ClipHistory.replaceImage(c.id, op(it)) } }
                        }, Modifier.weight(1f)) { Text(label, maxLines = 1) }
                    }
                }
            } else {
                c.link?.let { LinkCard(it, c.text) }
                OutlinedTextField(draft, { draft = it }, Modifier.fillMaxWidth().heightIn(min = 120.dp, max = 320.dp), label = { Text("Text") })
                if (draft != c.text) {
                    Button(onClick = { ClipHistory.edit(c.id, draft); ClipHistory.copy(ctx, c.copy(text = draft)); Toast.makeText(ctx, "Saved and copied", Toast.LENGTH_SHORT).show() }, Modifier.fillMaxWidth()) { Text("Save and copy") }
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Button(onClick = { ClipHistory.copy(ctx, c.copy(text = draft)); Toast.makeText(ctx, "Copied", Toast.LENGTH_SHORT).show() }, Modifier.weight(1f)) { Text("Copy", maxLines = 1) }
                OutlinedButton(onClick = { ClipHistory.sendToPc(c.copy(text = draft)); Toast.makeText(ctx, "Sent to PC", Toast.LENGTH_SHORT).show() }, Modifier.weight(1f)) { Text("To PC", maxLines = 1) }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                c.link?.let { url ->
                    OutlinedButton(onClick = { runCatching { ctx.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) } }, Modifier.weight(1f)) { Text("Open", maxLines = 1) }
                }
                OutlinedButton(onClick = {
                    val send = Intent(Intent.ACTION_SEND).apply {
                        if (c.isImage) { type = "image/png"; putExtra(Intent.EXTRA_STREAM, ClipHistory.uriFor(ctx, c)); addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION) }
                        else { type = "text/plain"; putExtra(Intent.EXTRA_TEXT, draft) }
                    }
                    ctx.startActivity(Intent.createChooser(send, null))
                }, Modifier.weight(1f)) { Text("Share", maxLines = 1) }
                OutlinedButton(onClick = { ClipHistory.togglePin(c.id) }, Modifier.weight(1f)) { Text(if (c.pinned) "Unpin" else "Pin", maxLines = 1) }
            }
            TextButton(onClick = onDelete, Modifier.fillMaxWidth()) { Text("Delete", color = Hb.Danger) }
        }
    }
}

private fun rotate(b: Bitmap) = Bitmap.createBitmap(b, 0, 0, b.width, b.height, Matrix().apply { postRotate(90f) }, true)
private fun mirror(b: Bitmap) = Bitmap.createBitmap(b, 0, 0, b.width, b.height, Matrix().apply { postScale(-1f, 1f) }, true)
private fun grey(b: Bitmap): Bitmap {
    val out = Bitmap.createBitmap(b.width, b.height, Bitmap.Config.ARGB_8888)
    android.graphics.Canvas(out).drawBitmap(b, 0f, 0f, Paint().apply { colorFilter = ColorMatrixColorFilter(ColorMatrix().apply { setSaturation(0f) }) })
    return out
}

@Composable
internal fun BackRow(title: String, onBack: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Hb.radius)).clickable(onClick = onBack).padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text("‹", style = MaterialTheme.typography.headlineMedium, color = Hb.Accent1)
        Spacer(Modifier.width(10.dp))
        Text(title, style = MaterialTheme.typography.titleLarge, color = Hb.Text)
    }
}
