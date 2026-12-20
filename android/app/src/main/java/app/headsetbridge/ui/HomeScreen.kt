package app.headsetbridge.ui

import kotlinx.coroutines.launch
import app.headsetbridge.core.Playback
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.Canvas
import app.headsetbridge.core.WaveStyle
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.material3.OutlinedButton
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.headsetbridge.R
import app.headsetbridge.core.CoreBridge
import app.headsetbridge.core.FoundPc
import app.headsetbridge.core.PairedPcStore
import app.headsetbridge.core.Perms
import app.headsetbridge.core.checklist
import kotlinx.coroutines.delay
import uniffi.hb_core_ffi.ConnState
import uniffi.hb_core_ffi.LatencyMode
import uniffi.hb_core_ffi.MediaCmd

private enum class Tab(val label: String, val icon: Int) {
    Stream("Stream", R.drawable.ic_headphones),
    Pcs("PCs", R.drawable.ic_computer),
    Share("Share", R.drawable.ic_share_sync),
    Settings("Settings", R.drawable.ic_settings),
}

@Composable
fun HomeScreen(onStartStreaming: () -> Unit, onStopStreaming: () -> Unit) {
    var tab by rememberSaveable { mutableStateOf(Tab.Stream) }
    val st = CoreBridge.settings
    val filesOn by st.fileSharing.collectAsStateWithLifecycle()
    val clipOn by st.clipboardSync.collectAsStateWithLifecycle()
    val smsOn by st.smsFromPc.collectAsStateWithLifecycle()
    // The Share tab exists only while something in it is turned on.
    val shareOn = filesOn || clipOn || smsOn
    val tabs = Tab.entries.filter { it != Tab.Share || shareOn }
    if (tab !in tabs) tab = Tab.Stream
    Scaffold(
        containerColor = Hb.Bg,
        bottomBar = {
            NavigationBar(containerColor = Hb.Surface, tonalElevation = 0.dp, modifier = Modifier.border(width = 0.5.dp, color = Hb.Outline)) {
                tabs.forEach { t ->
                    NavigationBarItem(
                        selected = tab == t,
                        onClick = { tab = t },
                        icon = { Icon(painterResource(t.icon), null) },
                        label = { Text(t.label) },
                        alwaysShowLabel = true,
                        colors = NavigationBarItemDefaults.colors(
                            selectedIconColor = Hb.Accent1,
                            selectedTextColor = Hb.Accent1,
                            indicatorColor = Hb.Accent1.copy(alpha = 0.14f),
                            unselectedIconColor = Hb.Muted,
                            unselectedTextColor = Hb.Muted,
                        ),
                    )
                }
            }
        },
    ) { inner ->
        Column(
            Modifier.padding(inner).consumeWindowInsets(inner).safeDrawingPadding()
                .verticalScroll(rememberScrollState()).padding(horizontal = 20.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Header()
            when (tab) {
                Tab.Stream -> StreamTab(onStartStreaming, onStopStreaming)
                Tab.Pcs -> PcsTab()
                Tab.Share -> ShareTab()
                Tab.Settings -> SettingsTab()
            }
            Spacer(Modifier.height(8.dp))
        }
    }
}

@Composable
private fun StreamTab(onStartStreaming: () -> Unit, onStopStreaming: () -> Unit) {
    val state by CoreBridge.shownState.collectAsStateWithLifecycle()
    val streaming by CoreBridge.streaming.collectAsStateWithLifecycle()
    val pcPlaying by CoreBridge.pcPlaying.collectAsStateWithLifecycle()
    val pcName by CoreBridge.pcName.collectAsStateWithLifecycle()
    val saved by CoreBridge.savedPc.collectAsStateWithLifecycle()
    val s = CoreBridge.settings
    val privacy by s.privacyMode.collectAsStateWithLifecycle()
    val silenceAll by s.silenceAll.collectAsStateWithLifecycle()
    val pauseOnPc by s.pauseWhenPcPlays.collectAsStateWithLifecycle()
    val volume by s.remoteVolume.collectAsStateWithLifecycle()
    val muted by s.remoteMuted.collectAsStateWithLifecycle()

    var level by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(streaming) {
        while (streaming) {
            val l = CoreBridge.sender.level()
            level = if (l > level) l else level * 0.8f + l * 0.2f
            delay(40)
        }
        level = 0f
    }
    val connected = state is ConnState.Connected
    val displayName = pcName ?: saved?.host ?: "your PC"

    HeroCard(
        state = state,
        streaming = streaming,
        level = level,
        pcName = displayName,
        privacy = privacy,
        silenceAll = silenceAll,
        pcPlaying = pcPlaying && pauseOnPc,
        muted = muted,
        onToggle = { if (streaming) onStopStreaming() else onStartStreaming() },
    )

    QuickTiles(privacy, silenceAll, s.pausePcWhilePlaying.collectAsStateWithLifecycle().value)

    AnimatedVisibility(connected, enter = expandVertically() + fadeIn(), exit = shrinkVertically() + fadeOut()) {
        Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
            Section("Volume on $displayName") {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    IconButton(
                        onClick = { CoreBridge.setRemoteMuted(!muted) },
                        modifier = Modifier.clip(CircleShape).background(if (muted) Hb.Warn.copy(alpha = 0.2f) else Hb.SurfaceHi),
                    ) {
                        Icon(painterResource(if (muted) R.drawable.ic_volume_off else R.drawable.ic_volume_up), if (muted) "Unmute on PC" else "Mute on PC", tint = if (muted) Hb.Warn else Hb.Text)
                    }
                    Spacer(Modifier.width(12.dp))
                    Slider(
                        value = volume,
                        onValueChange = { CoreBridge.setRemoteVolume(it) },
                        valueRange = 0f..4f,
                        enabled = !muted,
                        modifier = Modifier.weight(1f),
                        colors = SliderDefaults.colors(thumbColor = Hb.OnAccent, activeTrackColor = Hb.Accent1, inactiveTrackColor = Hb.Outline),
                    )
                    Spacer(Modifier.width(12.dp))
                    Text("${(volume * 100).toInt()}%", fontFamily = FontFamily.Monospace, color = Hb.Muted, modifier = Modifier.width(48.dp))
                }
                Text(if (muted) "Muted on the PC" else "How loud this phone plays on the PC", style = MaterialTheme.typography.bodySmall, color = Hb.Muted)
            }
            PcSoundCard(displayName)
            StopEverything()
        }
    }
}

/** The reverse direction: the PC's sound on this phone, plus the PC's media controls. */
@Composable
private fun PcSoundCard(pcName: String) {
    val want by CoreBridge.settings.pcAudio.collectAsStateWithLifecycle()
    val active by CoreBridge.pcStream.collectAsStateWithLifecycle()
    val np by CoreBridge.pcNowPlaying.collectAsStateWithLifecycle()
    Section("$pcName → this phone") {
        ToggleRow(
            "Play the PC's sound here",
            if (active) "Playing now. The PC's speakers stay silent." else "Hear everything the PC plays on this phone; the PC goes quiet.",
            want,
        ) { CoreBridge.setPcAudio(it) }
        AnimatedVisibility(np != null) {
            val n = np ?: return@AnimatedVisibility
            Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(Hb.radius)).background(Hb.SurfaceHi).padding(12.dp)) {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(
                    Modifier.size(44.dp).clip(RoundedCornerShape(12.dp)).background(Hb.AccentBrush),
                    contentAlignment = Alignment.Center,
                ) { Icon(painterResource(R.drawable.ic_computer), null, tint = Hb.OnAccent, modifier = Modifier.size(22.dp)) }
                Spacer(Modifier.width(12.dp))
                Column(Modifier.weight(1f)) {
                    Text(n.title.ifBlank { n.app }, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(listOf(n.artist, n.app).filter { it.isNotBlank() }.joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = Hb.Muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                MediaButton(R.drawable.ic_skip_previous, "Previous") { CoreBridge.pcMedia(MediaCmd.PREVIOUS) }
                MediaButton(if (n.playing) R.drawable.ic_pause else R.drawable.ic_play, if (n.playing) "Pause" else "Play", primary = true) { CoreBridge.pcMedia(MediaCmd.PLAY_PAUSE) }
                MediaButton(R.drawable.ic_skip_next, "Next") { CoreBridge.pcMedia(MediaCmd.NEXT) }
            }
            PcSeekBar(n.playing)
            }
        }
        PcVolumeRow()
    }
}

@Composable
private fun MediaButton(icon: Int, label: String, primary: Boolean = false, onClick: () -> Unit) {
    IconButton(onClick = onClick, modifier = Modifier.size(40.dp).clip(CircleShape).background(if (primary) Hb.Accent1 else Color.Transparent)) {
        Icon(painterResource(icon), label, tint = if (primary) Hb.OnAccent else Hb.Text, modifier = Modifier.size(22.dp))
    }
}

@Composable
private fun PcsTab() {
    val state by CoreBridge.shownState.collectAsStateWithLifecycle()
    val pcName by CoreBridge.pcName.collectAsStateWithLifecycle()
    val saved by CoreBridge.savedPc.collectAsStateWithLifecycle()
    val found by CoreBridge.discovery.found.collectAsStateWithLifecycle()
    PcsSection(found = found, saved = saved, state = state, pcName = pcName ?: saved?.host ?: "your PC")
    Text(
        "Phone and PC on the same Wi-Fi or hotspot? The PC appears here by itself. Otherwise enter its address (any network works if the PC is reachable).",
        style = MaterialTheme.typography.bodySmall,
        color = Hb.Muted,
        modifier = Modifier.padding(horizontal = 4.dp),
    )
}

@Composable
private fun SettingsTab() {
    val ctx = LocalContext.current
    val s = CoreBridge.settings
    val streaming by CoreBridge.streaming.collectAsStateWithLifecycle()
    val privacy by s.privacyMode.collectAsStateWithLifecycle()
    val silenceAll by s.silenceAll.collectAsStateWithLifecycle()
    val forward by s.forwardNotifications.collectAsStateWithLifecycle()
    val clip by s.clipboardSync.collectAsStateWithLifecycle()
    val smsOn by s.smsFromPc.collectAsStateWithLifecycle()
    val smsPerm = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted -> s.setSmsFromPc(granted) }
    val pauseOnPc by s.pauseWhenPcPlays.collectAsStateWithLifecycle()
    val autoConnect by s.autoConnect.collectAsStateWithLifecycle()
    val pausePc by s.pausePcWhilePlaying.collectAsStateWithLifecycle()
    val mode by s.latencyMode.collectAsStateWithLifecycle()
    // Re-check special accesses whenever the user comes back from system settings.
    var resumes by remember { mutableIntStateOf(0) }
    LifecycleResumeEffect(Unit) {
        resumes++
        onPauseOrDispose { }
    }
    val listenerOk = remember(resumes) { Perms.notificationAccess(ctx) }
    val dndOk = remember(resumes) { Perms.dndAccess(ctx) }

    var page by rememberSaveable { mutableStateOf<SettingsPage?>(null) }
    androidx.activity.compose.BackHandler(page != null) { page = null }
    val offer by s.offerStream.collectAsStateWithLifecycle()
    val away by s.stopWhenAway.collectAsStateWithLifecycle()
    val backupMsg = remember { mutableStateOf<String?>(null) }
    val saveBackup = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/json")) { uri ->
        if (uri != null) backupMsg.value = app.headsetbridge.core.Backup.save(ctx, uri).fold({ "Backup saved" }, { "Couldn't back up: ${it.message}" })
    }
    val openBackup = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) backupMsg.value = app.headsetbridge.core.Backup.restore(ctx, uri).exceptionOrNull()?.let { "Couldn't restore: ${it.message}" }
    }
    val open = page
    if (open == null) {
        PermissionsSection(resumes)
        SettingsMenu { page = it }
        return
    }
    PageHeader(open) { page = null }
    when (open) {
        SettingsPage.Streaming -> {
        Section("Latency") {
            val modes = listOf(LatencyMode.LOW to "Low", LatencyMode.BALANCED to "Balanced", LatencyMode.STABLE to "Stable")
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                modes.forEachIndexed { i, (m, label) ->
                    SegmentedButton(
                        selected = mode == m,
                        onClick = { s.setLatencyMode(m) },
                        enabled = !streaming,
                        shape = SegmentedButtonDefaults.itemShape(i, modes.size),
                        colors = SegmentedButtonDefaults.colors(activeContainerColor = Hb.Accent1, activeContentColor = Hb.OnAccent, inactiveContainerColor = Hb.SurfaceHi),
                    ) { Text(label) }
                }
            }
            Text(
                when (mode) {
                    LatencyMode.LOW -> "Fastest. Best on strong Wi-Fi or USB."
                    LatencyMode.BALANCED -> "Smooth on most home Wi-Fi."
                    LatencyMode.STABLE -> "Extra buffer for weak or busy networks."
                } + if (streaming) " Stop streaming to change." else "",
                style = MaterialTheme.typography.bodySmall,
                color = Hb.Muted,
            )
        }

        Section("Smart pause") {
            ToggleRow("Pause the PC when the phone plays", "Music or videos on the PC pause while your phone's sound plays in the headset, and resume after.", pausePc) { CoreBridge.setPausePcWhilePlaying(it) }
            ToggleRow("Pause phone when the PC plays", "Start a video on the PC and the phone's music pauses until it stops.", pauseOnPc) { s.setPauseWhenPcPlays(it) }
            ToggleRow("Connect automatically", "Connects to your paired PC when the app opens and finds it again if its address changes.", autoConnect) { s.setAutoConnect(it) }
            val autoStream by s.autoStream.collectAsStateWithLifecycle()
            ToggleRow("Start streaming when the app opens", "Sends the phone's sound as soon as the PC is connected. Android asks you to confirm capture each time.", autoStream) { s.setAutoStream(it) }
        }

        }
        SettingsPage.Sound -> {
        Section("Silence the phone") {
            ToggleRow("Silent phone", "Media plays only on the PC while streaming.", privacy) { s.setPrivacyMode(it) }
            ToggleRow(
                "Notification sounds on PC",
                "While streaming, notification, ringtone and system sounds stay off on the phone and your PC plays a chime or ring in the headset instead. Alarms always ring.",
                silenceAll,
            ) { s.setSilenceAll(it) }
            val stuck by CoreBridge.silenceStuck.collectAsStateWithLifecycle()
            if (silenceAll && (!dndOk || stuck)) {
                PermissionRow(
                    "Allow Do Not Disturb access",
                    if (stuck) "Your phone refused to mute the ringtone. Allow this, then start streaming again." else "Your phone needs it to turn the ringtone and notification sounds down.",
                ) { Perms.openDndAccess(ctx) }
            }
        }

        Section("Sound animation") {
            val wave by s.waveStyle.collectAsStateWithLifecycle()
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                WaveStyle.entries.forEach { w ->
                    Box(
                        Modifier.clip(RoundedCornerShape(50)).background(if (wave == w) Hb.Accent1 else Hb.SurfaceHi)
                            .clickable { s.setWaveStyle(w) }.padding(horizontal = 14.dp, vertical = 8.dp),
                    ) { Text(w.label, color = if (wave == w) Hb.OnAccent else Hb.Text) }
                }
            }
            var t by remember { mutableFloatStateOf(0f) }
            LaunchedEffect(Unit) { while (true) androidx.compose.runtime.withFrameMillis { t = it / 1000f } }
            SoundWave(level = 0.55f + 0.4f * kotlin.math.sin(t * 1.7f), style = wave)
        }

        }
        SettingsPage.Notifications -> {
        Section("Notifications & calls") {
            ToggleRow("Send to the PC", "Messages and incoming calls show on the PC and chime or ring in the headset.", forward) { s.setForwardNotifications(it) }
            if (!listenerOk && forward) {
                PermissionRow("Allow notification access", "Needed to forward notifications, calls and what's playing.") { Perms.openNotificationAccess(ctx) }
            }
        }

        }
        SettingsPage.Share -> {
        val filesOn by s.fileSharing.collectAsStateWithLifecycle()
        Section("Share & sync") {
            ToggleRow(
                "File sharing",
                "Send files to the PC and receive files from it. Shown in the Share tab.",
                filesOn,
            ) { s.setFileSharing(it) }
            ToggleRow(
                "Clipboard sync",
                "Text copied on the PC can be pasted here. Text you copy here goes to the PC when you open HeadsetBridge (Android allows reading the clipboard only then).",
                clip,
            ) { s.setClipboardSync(it) }
            ToggleRow(
                "Texts from the PC",
                "Your PC can send SMS through this phone (normal SMS charges apply). Only the paired PC can.",
                smsOn,
            ) { on ->
                if (on && !app.headsetbridge.core.Sms.permitted(ctx)) smsPerm.launch(android.Manifest.permission.SEND_SMS) else s.setSmsFromPc(on)
            }
        }

        }
        SettingsPage.Automatic -> {
        Section("Automatic") {
            ToggleRow(
                "Offer to stream when the PC is in reach",
                "A notification with a Stream button when this phone connects to your PC (Android asks before every start, so it can't start on its own).",
                offer,
            ) { s.setOfferStream(it) }
            ToggleRow(
                "Stop when the PC is gone",
                "Stops streaming after the PC has been out of reach for ${app.headsetbridge.core.AutoRules.AWAY_MINUTES} minutes, to save battery.",
                away,
            ) { s.setStopWhenAway(it) }
        }

        }
        SettingsPage.Appearance -> AppearanceSection()
        SettingsPage.Backup -> {
        Section("Backup") {
            Text(
                "One file with your settings, the paired PC and this phone's identity, so the PC still knows this phone after a reinstall. Keep it private.",
                style = MaterialTheme.typography.bodySmall,
                color = Hb.Muted,
            )
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { saveBackup.launch("HeadsetBridge phone backup.json") }) { Text("Back up…") }
                OutlinedButton(onClick = { openBackup.launch(arrayOf("application/json", "text/plain", "*/*")) }) { Text("Restore…") }
            }
            backupMsg.value?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = Hb.Muted) }
        }

        }
        SettingsPage.Advanced -> {
            Advanced(streaming)
        Text(
            "Android doesn't let apps capture notification and ringtone sound, so HeadsetBridge sends them as alerts and the PC plays its own chime or ring in your headset.",
            style = MaterialTheme.typography.bodySmall,
            color = Hb.Muted,
            modifier = Modifier.padding(horizontal = 4.dp, vertical = 8.dp),
        )
        }
        SettingsPage.About -> {
            AboutSection()
            UpdatesSection()
        }
    }
}

/** Every permission the app uses, with its state and a button to grant it. */
@Composable
private fun PermissionsSection(resumes: Int) {
    val ctx = LocalContext.current
    val items = remember(resumes) { Perms.checklist(ctx) }
    val missing = items.filter { !it.granted }
    // Everything allowed: nothing to show at all.
    if (missing.isEmpty()) return
    Section("Permissions · ${missing.size} to allow") {
        for (p in missing) PermissionRow(p.title, p.why) { p.grant(ctx) }
    }
}

@Composable
private fun PermissionRow(title: String, help: String, onGrant: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Hb.radius)).background(Hb.Warn.copy(alpha = 0.12f)).padding(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleSmall, color = Hb.Warn)
            Text(help, style = MaterialTheme.typography.bodySmall, color = Hb.Muted)
        }
        Spacer(Modifier.width(8.dp))
        FilledTonalButton(onClick = onGrant) { Text("Allow") }
    }
}

@Composable
private fun Header() {
    Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 8.dp)) {
        androidx.compose.foundation.Image(painterResource(R.drawable.app_logo), null, modifier = Modifier.size(44.dp))
        Spacer(Modifier.width(12.dp))
        Column {
            Text("HeadsetBridge", style = MaterialTheme.typography.titleLarge)
            Text(CoreBridge.deviceName, style = MaterialTheme.typography.bodySmall, color = Hb.Muted)
        }
    }
}

@Composable
private fun HeroCard(
    state: ConnState,
    streaming: Boolean,
    level: Float,
    pcName: String,
    privacy: Boolean,
    silenceAll: Boolean,
    pcPlaying: Boolean,
    muted: Boolean,
    onToggle: () -> Unit,
) {
    val connected = state is ConnState.Connected
    Box(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(Hb.radius * 2))
            .background(Brush.verticalGradient(listOf(Hb.HeroTop, Hb.Surface)))
            .border(1.dp, Hb.Outline, RoundedCornerShape(Hb.radius * 2))
            .padding(24.dp),
    ) {
        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
            BigButton(streaming = streaming, enabled = connected || streaming, level = level, onClick = onToggle)
            val (title, sub) = when {
                streaming && connected && muted -> "Muted on $pcName" to "Unmute below to hear it again."
                streaming && connected -> "Playing on $pcName" to "Play anything: it comes out of the PC's headset."
                streaming -> "Reconnecting…" to "Capture keeps running; sound resumes when the PC is back."
                state is ConnState.AwaitingApproval -> "Approve on $pcName" to "Check that the PC shows this code:"
                state is ConnState.Connected -> "Ready" to "Tap to send this phone's sound to $pcName."
                state is ConnState.Connecting -> "Connecting to $pcName…" to "Make sure HeadsetBridge is open on the PC."
                state is ConnState.Disconnected -> "Looking for $pcName…" to "Retrying. Same Wi-Fi? Is the PC app running?"
                state is ConnState.Rejected -> "The PC said no" to "Pick the PC again below to retry pairing."
                else -> "Choose your PC" to "Pick it from the list below — it appears when HeadsetBridge runs on it."
            }
            Text(title, style = MaterialTheme.typography.headlineSmall, color = Hb.Text, textAlign = androidx.compose.ui.text.style.TextAlign.Center, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(sub, style = MaterialTheme.typography.bodyMedium, color = Hb.Muted, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
            if (state is ConnState.AwaitingApproval) {
                Text(
                    state.code.chunked(3).joinToString(" "),
                    fontSize = 44.sp, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.Bold, color = Hb.Text,
                    modifier = Modifier.clip(RoundedCornerShape(Hb.radius)).background(Hb.SurfaceHi).padding(horizontal = 20.dp, vertical = 6.dp),
                )
            }
            @OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
            androidx.compose.foundation.layout.FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (state is ConnState.Connected) Chip("● ${"%.0f".format(state.rttMs)} ms", Hb.Ok)
                val host = CoreBridge.savedPc.collectAsStateWithLifecycle().value?.host
                val link = remember(host, connected) { host?.let { app.headsetbridge.core.LocalNetwork.linkTo(it) } }
                if (connected && link != null) Chip(link, Hb.Accent1)
                if (streaming && privacy) Chip(if (silenceAll) "Fully silent" else "Phone silent", Hb.Accent2)
                if (pcPlaying) Chip("PC playing", Hb.Warn)
            }
        }
    }
}

/** A live sound animation of what the phone is sending, in the style chosen in Settings. */
@Composable
private fun SoundWave(level: Float, style: WaveStyle = CoreBridge.settings.waveStyle.collectAsStateWithLifecycle().value) {
    if (style == WaveStyle.Bars) {
        ScrollingBars(level)
        return
    }
    var t by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(Unit) { while (true) androidx.compose.runtime.withFrameMillis { t = it / 1000f } }
    val lvl = kotlin.math.sqrt(level.coerceIn(0f, 1f))
    val live = lvl > 0.02f
    Canvas(Modifier.fillMaxWidth().height(56.dp)) {
        val h = size.height
        val w = size.width
        val mid = h / 2f
        fun mixc(f: Float) = androidx.compose.ui.graphics.lerp(Hb.Accent1, Hb.Accent2, f.coerceIn(0f, 1f))
        val idle = Hb.Outline
        when (style) {
            WaveStyle.Equalizer -> {
                val n = 24
                val gap = 4.dp.toPx()
                val bw = (w - gap * (n - 1)) / n
                for (k in 0 until n) {
                    val tilt = 1f - 0.55f * k / n
                    val wave = 0.4f + 0.6f * (kotlin.math.sin(k * 0.9f + t * 5f) * 0.5f + 0.5f)
                    val bh = (3.dp.toPx() + (h - 3.dp.toPx()) * lvl * wave * tilt).coerceIn(3.dp.toPx(), h)
                    val x = k * (bw + gap)
                    val col = if (live) mixc(k / n.toFloat()) else idle
                    drawRoundRect(col, Offset(x, h - bh), Size(bw, bh), androidx.compose.ui.geometry.CornerRadius(2.dp.toPx()))
                    if (live) drawRoundRect(col.copy(alpha = 0.8f), Offset(x, (h - bh - 5.dp.toPx()).coerceAtLeast(0f)), Size(bw, 2.dp.toPx()), androidx.compose.ui.geometry.CornerRadius(1.dp.toPx()))
                }
            }
            WaveStyle.Ribbon -> {
                val amp = mid * lvl.coerceAtLeast(0.04f)
                listOf(Triple(0.35f, 1.3f, 0f), Triple(0.6f, 1.0f, 1.7f), Triple(1f, 0.8f, 3.1f)).forEachIndexed { i, (alpha, speed, phase) ->
                    val path = Path()
                    val steps = (w / 3.dp.toPx()).toInt().coerceAtLeast(8)
                    for (s in 0..steps) {
                        val u = s / steps.toFloat()
                        val env = kotlin.math.sin(u * Math.PI.toFloat())
                        val y = (kotlin.math.sin(u * 9f + t * 3f * speed + phase) * 0.6f + kotlin.math.sin(u * 4f - t * 2f * speed) * 0.4f) * amp * env
                        if (s == 0) path.moveTo(0f, mid + y) else path.lineTo(u * w, mid + y)
                    }
                    drawPath(path, if (live) mixc(i / 2f).copy(alpha = alpha) else idle, style = Stroke(width = (if (i == 2) 3 else 2).dp.toPx(), cap = androidx.compose.ui.graphics.StrokeCap.Round))
                }
            }
            WaveStyle.Dots -> {
                val n = 24
                val step = w / n
                for (k in 0 until n) {
                    val wave = 0.5f + 0.5f * kotlin.math.sin(k * 0.45f - t * 4.5f)
                    val r = 2.dp.toPx() + (mid - 2.dp.toPx()) * lvl * wave
                    drawCircle(if (live) mixc(k / n.toFloat()) else idle, r.coerceAtLeast(2.dp.toPx()), Offset(step * (k + 0.5f), mid))
                }
            }
            else -> { // Orb
                val c = Offset(w / 2f, mid)
                for (k in 0 until 3) {
                    val phase = (t * (0.4f + lvl * 0.9f) + k / 3f) % 1f
                    val r = mid * (0.35f + 0.65f * phase) * (0.6f + 0.4f * lvl)
                    drawCircle(Hb.Accent1.copy(alpha = (1f - phase) * 0.8f * lvl.coerceAtLeast(0.15f)), r, c, style = Stroke(2.dp.toPx()))
                }
                drawCircle(mixc(0.5f), mid * (0.28f + 0.2f * lvl * (0.7f + 0.3f * kotlin.math.abs(kotlin.math.sin(t * 9f)))), c)
                for (side in listOf(-1f, 1f)) for (k in 1..6) {
                    val x = c.x + side * (mid + k * (w / 2f - mid) / 7f)
                    val bh = ((3.dp.toPx() + h * 0.45f * lvl * (0.5f + 0.5f * kotlin.math.sin(k * 0.8f - t * 5f))) * (1f - k / 8f)).coerceAtLeast(3.dp.toPx())
                    drawRoundRect(mixc(k / 6f).copy(alpha = if (live) 0.9f else 0.25f), Offset(x - 1.5.dp.toPx(), mid - bh / 2), Size(3.dp.toPx(), bh), androidx.compose.ui.geometry.CornerRadius(1.dp.toPx()))
                }
            }
        }
    }
}

/** Scrolling history of the level: the classic look. */
@Composable
private fun ScrollingBars(level: Float) {
    val bars = 32
    val history = remember { androidx.compose.runtime.mutableStateListOf<Float>().apply { repeat(bars) { add(0f) } } }
    LaunchedEffect(Unit) {
        while (true) {
            kotlinx.coroutines.delay(60)
            history.removeAt(0)
            history.add(waveSample(levelRef.floatValue))
        }
    }
    levelRef.floatValue = level
    Canvas(Modifier.fillMaxWidth().height(56.dp)) {
        val w = size.width / bars
        val mid = size.height / 2f
        history.forEachIndexed { i, v ->
            val h = (v * size.height).coerceAtLeast(3.dp.toPx())
            val a = 0.35f + 0.65f * (i + 1f) / bars
            drawRoundRect(
                Brush.verticalGradient(listOf(Hb.Accent1.copy(alpha = a), Hb.Accent2.copy(alpha = a)), startY = mid - h / 2, endY = mid + h / 2),
                topLeft = Offset(i * w + w * 0.2f, mid - h / 2),
                size = Size(w * 0.6f, h),
                cornerRadius = androidx.compose.ui.geometry.CornerRadius(w, w),
            )
        }
    }
}

private val levelRef = androidx.compose.runtime.mutableFloatStateOf(0f)

/** Bar height for a sound level: louder is taller, with a little life so quiet music still moves. */
internal fun waveSample(level: Float, jitter: Float = kotlin.random.Random.nextFloat()): Float {
    val l = kotlin.math.sqrt(level.coerceIn(0f, 1f))
    return if (l < 0.02f) 0f else (l * (0.6f + 0.4f * jitter)).coerceIn(0f, 1f)
}

@Composable
private fun BigButton(streaming: Boolean, enabled: Boolean, level: Float, onClick: () -> Unit) {
    val pulse = rememberInfiniteTransition(label = "pulse")
    val phase by pulse.animateFloat(0f, 1f, infiniteRepeatable(tween(2200, easing = LinearEasing), RepeatMode.Restart), label = "phase")
    val lvl by animateFloatAsState(level.coerceIn(0f, 1f), tween(90), label = "lvl")
    val press by animateFloatAsState(if (streaming) 1f + lvl * 0.08f else 1f, tween(120, easing = FastOutSlowInEasing), label = "scale")
    val fill by animateColorAsState(if (enabled) Hb.Accent1 else Hb.SurfaceHi, label = "fill")
    Box(Modifier.size(240.dp), contentAlignment = Alignment.Center) {
        Canvas(Modifier.fillMaxSize()) {
            val r0 = size.minDimension / 2f * 0.62f
            if (streaming) {
                for (k in 0 until 3) {
                    val p = (phase + k / 3f) % 1f
                    drawCircle(Hb.Accent2.copy(alpha = (1f - p) * (0.18f + lvl * 0.35f)), radius = r0 + p * size.minDimension * 0.2f, style = Stroke(width = 2.dp.toPx()))
                }
                // Radial spectrum: 48 bars around the button that move with the sound.
                val n = 48
                val c = center
                val base = r0 + 10.dp.toPx()
                val t = phase * 2f * Math.PI.toFloat()
                for (k in 0 until n) {
                    val a = k * 2f * Math.PI.toFloat() / n
                    val wob = 0.5f + 0.5f * kotlin.math.sin(a * 3f + t * 2f) * kotlin.math.cos(a * 5f - t * 3f)
                    val len = 3.dp.toPx() + size.minDimension * 0.13f * lvl * (0.35f + 0.65f * wob)
                    val dx = kotlin.math.cos(a); val dy = kotlin.math.sin(a)
                    drawLine(
                        androidx.compose.ui.graphics.lerp(Hb.Accent1, Hb.Accent2, (kotlin.math.sin(a) + 1f) / 2f),
                        Offset(c.x + dx * base, c.y + dy * base),
                        Offset(c.x + dx * (base + len), c.y + dy * (base + len)),
                        strokeWidth = 3.dp.toPx(),
                        cap = androidx.compose.ui.graphics.StrokeCap.Round,
                    )
                }
            } else if (enabled) {
                drawCircle(Hb.Accent1.copy(alpha = 0.25f), radius = r0 + 14.dp.toPx(), style = Stroke(width = 2.dp.toPx()))
            }
        }
        Box(
            Modifier.size(128.dp).scale(press).clip(CircleShape)
                .background(if (enabled) Brush.linearGradient(listOf(fill, if (Hb.look.gradients) Hb.Accent2 else fill)) else Brush.linearGradient(listOf(fill, fill)))
                .clickable(enabled = enabled, interactionSource = remember { MutableInteractionSource() }, indication = null, onClick = onClick),
            contentAlignment = Alignment.Center,
        ) {
            Canvas(Modifier.size(40.dp)) {
                if (streaming) {
                    drawRoundRect(Hb.OnAccent, topLeft = Offset(size.width * 0.15f, size.height * 0.15f), size = Size(size.width * 0.7f, size.height * 0.7f), cornerRadius = androidx.compose.ui.geometry.CornerRadius(8f, 8f))
                } else {
                    val p = Path().apply {
                        moveTo(size.width * 0.28f, size.height * 0.12f)
                        lineTo(size.width * 0.9f, size.height * 0.5f)
                        lineTo(size.width * 0.28f, size.height * 0.88f)
                        close()
                    }
                    drawPath(p, if (enabled) Hb.OnAccent else Hb.Muted)
                }
            }
        }
    }
}

@Composable
private fun PcsSection(found: List<FoundPc>, saved: app.headsetbridge.core.PairedPc?, state: ConnState, pcName: String) {
    var manual by remember { mutableStateOf(false) }
    var host by remember(saved) { mutableStateOf(saved?.host.orEmpty()) }
    var port by remember(saved) { mutableStateOf((saved?.port ?: PairedPcStore.DEFAULT_PORT).toString()) }
    DisposableEffect(Unit) {
        CoreBridge.discovery.acquire()
        onDispose { CoreBridge.discovery.release() }
    }
    Section("Your PCs") {
        if (found.isEmpty()) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp, color = Hb.Accent2)
                Spacer(Modifier.width(12.dp))
                Text("Searching your network…", color = Hb.Muted)
            }
        }
        val labels by CoreBridge.labels.state.collectAsStateWithLifecycle()
        var showHidden by remember { mutableStateOf(false) }
        var renaming by remember { mutableStateOf<FoundPc?>(null) }
        // The paired PC is never hidden, so it can't vanish while in use.
        val hiddenPcs = found.filter { it.fp in labels.hidden && it.fp != saved?.fingerprintHex }
        val visible = if (showHidden) found else found - hiddenPcs.toSet()
        visible.forEach { pc ->
            val paired = saved?.fingerprintHex == pc.fp
            val current = paired && state is ConnState.Connected
            val isHidden = pc in hiddenPcs
            var menu by remember(pc.fp) { mutableStateOf(false) }
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(Hb.radius))
                    .background(if (current) Hb.Accent1.copy(alpha = 0.16f) else Hb.SurfaceHi)
                    .clickable { CoreBridge.connect(pc) }
                    .padding(start = 14.dp, top = 8.dp, bottom = 8.dp, end = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(painterResource(R.drawable.ic_computer), null, tint = if (current) Hb.Accent1 else if (isHidden) Hb.Muted else Hb.Text)
                Spacer(Modifier.width(14.dp))
                Column(Modifier.weight(1f)) {
                    val shown = labels.nameFor(pc.fp, pc.name)
                    Text(shown, style = MaterialTheme.typography.titleMedium, color = if (isHidden) Hb.Muted else Hb.Text)
                    // While connected, show the address the link really uses, not an older announcement.
                    val host = if (current && saved != null) saved.host else pc.host
                    val port = if (current && saved != null) saved.port else pc.port
                    val sub = if (shown != pc.name) "${pc.name} · $host" else "$host:$port"
                    Text(sub, style = MaterialTheme.typography.bodySmall, color = Hb.Muted, fontFamily = FontFamily.Monospace)
                }
                when {
                    current -> Chip("Connected", Hb.Ok)
                    paired -> Chip("Paired", Hb.Accent2)
                    isHidden -> Chip("Hidden", Hb.Muted)
                    else -> Chip("Tap to pair", Hb.Muted)
                }
                Box {
                    IconButton(onClick = { menu = true }) { Text("⋮", style = MaterialTheme.typography.titleLarge, color = Hb.Muted) }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        DropdownMenuItem(text = { Text("Rename") }, onClick = { menu = false; renaming = pc })
                        if (labels.names[pc.fp] != null) {
                            DropdownMenuItem(text = { Text("Use PC's own name") }, onClick = { menu = false; CoreBridge.renamePc(pc, "") })
                        }
                        if (!paired) {
                            DropdownMenuItem(
                                text = { Text(if (isHidden) "Show in list" else "Hide from list") },
                                onClick = { menu = false; CoreBridge.hidePc(pc.fp, !isHidden) },
                            )
                        }
                    }
                }
            }
        }
        if (hiddenPcs.isNotEmpty()) {
            TextButton(onClick = { showHidden = !showHidden }) {
                Text(if (showHidden) "Hide hidden PCs" else "Show ${hiddenPcs.size} hidden PC" + if (hiddenPcs.size > 1) "s" else "", color = Hb.Muted)
            }
        }
        renaming?.let { pc ->
            var text by remember(pc.fp) { mutableStateOf(labels.nameFor(pc.fp, pc.name)) }
            AlertDialog(
                onDismissRequest = { renaming = null },
                title = { Text("Rename PC") },
                text = {
                    Column {
                        OutlinedTextField(text, { text = it.take(40) }, singleLine = true, label = { Text("Name on this phone") }, modifier = Modifier.fillMaxWidth())
                        Text("Only changes the name on this phone. Leave empty for \"${pc.name}\".", style = MaterialTheme.typography.bodySmall, color = Hb.Muted)
                    }
                },
                confirmButton = { TextButton(onClick = { CoreBridge.renamePc(pc, if (text.trim() == pc.name) "" else text); renaming = null }) { Text("Save") } },
                dismissButton = { TextButton(onClick = { renaming = null }) { Text("Cancel") } },
            )
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            TextButton(onClick = { manual = !manual }) { Text(if (manual) "Hide manual address" else "Enter address manually") }
            Spacer(Modifier.weight(1f))
            if (saved != null) TextButton(onClick = { CoreBridge.forgetPc() }) { Text("Forget $pcName", color = Hb.Danger) }
        }
        AnimatedVisibility(manual) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(host, { host = it.trim() }, label = { Text("PC address") }, singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri), modifier = Modifier.fillMaxWidth())
                OutlinedTextField(port, { port = it.filter(Char::isDigit).take(5) }, label = { Text("Port") }, singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number), modifier = Modifier.fillMaxWidth())
                Button(onClick = { CoreBridge.connect(host, port.toIntOrNull() ?: PairedPcStore.DEFAULT_PORT) }, enabled = host.isNotBlank(), modifier = Modifier.fillMaxWidth()) {
                    Text("Connect")
                }
                val mine = remember { app.headsetbridge.core.LocalNetwork.addresses() }
                if (mine.isNotEmpty()) {
                    Text("This phone: " + mine.joinToString(" · ") { "${it.first} ${it.second}" }, style = MaterialTheme.typography.bodySmall, color = Hb.Muted)
                }
                Text(
                    "No internet needed. Without a router: turn on this phone's Hotspot, USB tethering or Bluetooth tethering " +
                        "(Settings → Hotspot), join it from the PC (for Bluetooth: pair the phone and connect to \"Network access point\"), " +
                        "then enter the PC's address shown in the PC app. Bluetooth works but adds delay; choose Stable on the PC.",
                    style = MaterialTheme.typography.bodySmall, color = Hb.Muted,
                )
            }
        }
    }
}

@Composable
private fun Advanced(streaming: Boolean) {
    var open by remember { mutableStateOf(false) }
    val click = remember { LatencyClick() }
    DisposableEffect(Unit) { onDispose { click.release() } }
    Section("Advanced") {
        TextButton(onClick = { open = !open }) { Text(if (open) "Hide" else "Show latency test") }
        AnimatedVisibility(open) {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text("Plays a short click; the PC shows how long it took to reach the headset.", style = MaterialTheme.typography.bodySmall, color = Hb.Muted)
                FilledTonalButton(onClick = { click.fire() }, enabled = streaming, modifier = Modifier.fillMaxWidth()) { Text("Play test click") }
            }
        }
    }
}

@Composable
internal fun Section(title: String, content: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(title.uppercase(), style = MaterialTheme.typography.labelMedium, color = Hb.Accent2, fontWeight = FontWeight.Bold, modifier = Modifier.padding(start = 4.dp))
        Column(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(Hb.radius * 1.4f)).background(Hb.Surface).border(1.dp, Hb.Outline, RoundedCornerShape(Hb.radius * 1.4f)).padding(18.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) { content() }
    }
}

@Composable
internal fun ToggleRow(title: String, help: String, checked: Boolean, enabled: Boolean = true, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(enabled = enabled) { onChange(!checked) }.padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleMedium, color = if (enabled) Hb.Text else Hb.Muted)
            Text(help, style = MaterialTheme.typography.bodySmall, color = Hb.Muted)
        }
        Spacer(Modifier.width(12.dp))
        Switch(checked, onChange, enabled = enabled, colors = SwitchDefaults.colors(checkedTrackColor = Hb.Accent1, checkedThumbColor = Hb.OnAccent, uncheckedTrackColor = Hb.SurfaceHi))
    }
}

@Composable
private fun Chip(text: String, color: Color) {
    Text(
        text,
        style = MaterialTheme.typography.labelMedium,
        color = color,
        fontWeight = FontWeight.SemiBold,
        modifier = Modifier.clip(RoundedCornerShape(50)).background(color.copy(alpha = 0.15f)).padding(horizontal = 10.dp, vertical = 4.dp),
    )
}

/** One tap stops both directions; shown while anything is playing. */
@Composable
private fun StopEverything() {
    val ctx = LocalContext.current
    val streaming by CoreBridge.streaming.collectAsStateWithLifecycle()
    val pc by CoreBridge.pcStream.collectAsStateWithLifecycle()
    val want by CoreBridge.settings.pcAudio.collectAsStateWithLifecycle()
    AnimatedVisibility(streaming || pc || want) {
        androidx.compose.material3.OutlinedButton(
            onClick = { CoreBridge.stopEverything(ctx) },
            modifier = Modifier.fillMaxWidth().padding(top = 8.dp).height(52.dp),
            shape = RoundedCornerShape(Hb.radius),
            border = androidx.compose.foundation.BorderStroke(1.dp, Hb.Danger.copy(alpha = 0.6f)),
            colors = androidx.compose.material3.ButtonDefaults.outlinedButtonColors(contentColor = Hb.Danger),
        ) {
            Text("Stop everything", fontWeight = FontWeight.SemiBold)
        }
    }
}

/** Track position on the PC, draggable to seek. Hidden when the PC's player gives no length. */
@Composable
private fun PcSeekBar(playing: Boolean) {
    val pr by CoreBridge.pcProgress.collectAsStateWithLifecycle()
    val p = pr?.copy(playing = playing) ?: return
    if (p.lengthMs <= 0) return
    var now by remember { mutableStateOf(android.os.SystemClock.elapsedRealtime()) }
    LaunchedEffect(p, playing) {
        while (true) {
            now = android.os.SystemClock.elapsedRealtime()
            kotlinx.coroutines.delay(500)
        }
    }
    var dragging by remember { mutableStateOf<Float?>(null) }
    val pos = p.positionAt(now)
    val frac = dragging ?: (pos.toFloat() / p.lengthMs).coerceIn(0f, 1f)
    androidx.compose.material3.Slider(
        value = frac,
        onValueChange = { dragging = it },
        onValueChangeFinished = {
            dragging?.let { CoreBridge.pcSeek((it * p.lengthMs).toLong()) }
            dragging = null
        },
        modifier = Modifier.fillMaxWidth().padding(top = 6.dp).height(28.dp),
        colors = SliderDefaults.colors(thumbColor = Hb.Accent1, activeTrackColor = Hb.Accent1, inactiveTrackColor = Hb.Outline),
    )
    Row(Modifier.fillMaxWidth()) {
        val shown = if (dragging != null) (dragging!! * p.lengthMs).toLong() else pos
        Text(Playback.fmt(shown), style = MaterialTheme.typography.labelSmall, color = Hb.Muted)
        Spacer(Modifier.weight(1f))
        Text(Playback.fmt(p.lengthMs), style = MaterialTheme.typography.labelSmall, color = Hb.Muted)
    }
}

/** The PC's own output volume, set from the phone. */
@Composable
private fun PcVolumeRow() {
    val v by CoreBridge.pcVolume.collectAsStateWithLifecycle()
    val (level, muted) = v ?: return
    var dragging by remember { mutableStateOf<Float?>(null) }
    Row(Modifier.fillMaxWidth().padding(top = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("PC volume", style = MaterialTheme.typography.bodyMedium, color = Hb.Muted)
        Spacer(Modifier.width(12.dp))
        androidx.compose.material3.Slider(
            value = dragging ?: level,
            onValueChange = { dragging = it; CoreBridge.setPcVolume(it) },
            onValueChangeFinished = { dragging = null },
            modifier = Modifier.weight(1f).height(28.dp),
            colors = SliderDefaults.colors(thumbColor = Hb.Accent2, activeTrackColor = Hb.Accent2, inactiveTrackColor = Hb.Outline),
        )
        Spacer(Modifier.width(10.dp))
        Text(
            if (muted) "Silent" else "${((dragging ?: level) * 100).toInt()}%",
            style = MaterialTheme.typography.labelMedium, color = Hb.Muted, modifier = Modifier.width(44.dp),
        )
    }
}

@Composable
private fun UpdatesSection() {
    val ctx = LocalContext.current
    val scope = androidx.compose.runtime.rememberCoroutineScope()
    val st by app.headsetbridge.core.Updater.state.collectAsStateWithLifecycle()
    val check by CoreBridge.settings.checkUpdates.collectAsStateWithLifecycle()
    val autoDl by CoreBridge.settings.autoDownloadUpdates.collectAsStateWithLifecycle()
    Section("Updates") {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text("HeadsetBridge ${app.headsetbridge.core.Updater.current}", style = MaterialTheme.typography.titleMedium)
                val (line, col) = when (val s = st) {
                    app.headsetbridge.core.Updater.State.Idle -> "Not checked yet" to Hb.Muted
                    app.headsetbridge.core.Updater.State.Checking -> "Checking GitHub…" to Hb.Muted
                    app.headsetbridge.core.Updater.State.UpToDate -> "You have the latest version" to Hb.Ok
                    is app.headsetbridge.core.Updater.State.Available -> "Version ${s.r.version} is available" to Hb.Accent1
                    is app.headsetbridge.core.Updater.State.Downloading -> "Downloading and verifying ${s.version}…" to Hb.Muted
                    is app.headsetbridge.core.Updater.State.Ready -> "Version ${s.r.version} is ready to install" to Hb.Ok
                    is app.headsetbridge.core.Updater.State.Failed -> s.message to Hb.Danger
                }
                Text(line, style = MaterialTheme.typography.bodySmall, color = col)
            }
            when (val s = st) {
                is app.headsetbridge.core.Updater.State.Available ->
                    androidx.compose.material3.Button(onClick = { scope.launch { app.headsetbridge.core.Updater.download(ctx, s.r) } }) { Text("Download") }
                is app.headsetbridge.core.Updater.State.Ready ->
                    androidx.compose.material3.Button(onClick = { app.headsetbridge.core.Updater.install(ctx, s.file) }) { Text("Install") }
                app.headsetbridge.core.Updater.State.Checking, is app.headsetbridge.core.Updater.State.Downloading ->
                    androidx.compose.material3.CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
                else -> FilledTonalButton(onClick = { scope.launch { app.headsetbridge.core.Updater.check() } }) { Text("Check now") }
            }
        }
        if (st is app.headsetbridge.core.Updater.State.Ready && !app.headsetbridge.core.Updater.canInstall(ctx)) {
            Text(
                "To install, Android needs \"Install unknown apps\" turned on for HeadsetBridge (one time).",
                style = MaterialTheme.typography.bodySmall, color = Hb.Muted,
            )
            FilledTonalButton(onClick = { app.headsetbridge.core.Updater.openInstallPermission(ctx) }) { Text("Allow installing updates") }
        }
        val notes = when (val s = st) {
            is app.headsetbridge.core.Updater.State.Available -> s.r.notes
            is app.headsetbridge.core.Updater.State.Ready -> s.r.notes
            else -> ""
        }
        if (notes.isNotBlank()) {
            Text(notes.trim(), style = MaterialTheme.typography.bodySmall, color = Hb.Muted, maxLines = 6, overflow = TextOverflow.Ellipsis)
        }
        ToggleRow("Check for updates", "Asks GitHub for the latest release when the app opens and every 6 hours.", check) {
            CoreBridge.settings.setCheckUpdates(it)
        }
        ToggleRow("Download updates automatically", "Gets and verifies a new version in the background. Android asks you before it installs.", autoDl) {
            CoreBridge.settings.setAutoDownloadUpdates(it)
        }
    }
}

/** Pops up once when a downloaded update is ready, so the user can install it right away. */
@Composable
fun UpdateReadyPrompt() {
    val ctx = LocalContext.current
    val st by app.headsetbridge.core.Updater.state.collectAsStateWithLifecycle()
    val ready = st as? app.headsetbridge.core.Updater.State.Ready ?: return
    var dismissed by androidx.compose.runtime.saveable.rememberSaveable(ready.r.version) { androidx.compose.runtime.mutableStateOf(false) }
    if (dismissed) return
    androidx.compose.material3.AlertDialog(
        onDismissRequest = { dismissed = true },
        title = { Text("Update ready") },
        text = { Text("HeadsetBridge ${ready.r.version} is downloaded and verified. Install it now?") },
        confirmButton = {
            androidx.compose.material3.Button(onClick = {
                dismissed = true
                app.headsetbridge.core.Updater.install(ctx, ready.file)
            }) { Text(if (app.headsetbridge.core.Updater.canInstall(ctx)) "Install" else "Allow and install") }
        },
        dismissButton = { androidx.compose.material3.TextButton(onClick = { dismissed = true }) { Text("Later") } },
    )
}


/** One-tap switches for what people change most while listening. */
@Composable
private fun QuickTiles(silent: Boolean, pcSounds: Boolean, pausePc: Boolean) {
    val s = CoreBridge.settings
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        QuickTile("Silent phone", silent, Modifier.weight(1f)) { s.setPrivacyMode(!silent) }
        QuickTile("PC sounds", pcSounds, Modifier.weight(1f)) { s.setSilenceAll(!pcSounds) }
        QuickTile("Pause PC", pausePc, Modifier.weight(1f)) { CoreBridge.setPausePcWhilePlaying(!pausePc) }
    }
}

@Composable
private fun QuickTile(label: String, on: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val bg by animateColorAsState(if (on) Hb.Accent1.copy(alpha = 0.18f) else Hb.Surface, label = "tile")
    val fg by animateColorAsState(if (on) Hb.Accent1 else Hb.Muted, label = "tileFg")
    Column(
        modifier.clip(RoundedCornerShape(Hb.radius * 1.4f)).background(bg)
            .border(1.dp, if (on) Hb.Accent1.copy(alpha = 0.5f) else Hb.Outline, RoundedCornerShape(Hb.radius * 1.4f))
            .clickable(onClick = onClick).padding(vertical = 14.dp, horizontal = 10.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(if (on) "On" else "Off", style = MaterialTheme.typography.labelMedium, color = fg, fontWeight = FontWeight.Bold)
        Text(label, style = MaterialTheme.typography.bodyMedium, color = Hb.Text, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}
