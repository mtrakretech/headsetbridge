package app.headsetbridge

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import app.headsetbridge.capture.CaptureService
import app.headsetbridge.core.CoreBridge
import app.headsetbridge.ui.HbTheme
import app.headsetbridge.ui.HomeScreen
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.hb_core_ffi.ConnState

class MainActivity : ComponentActivity() {
    companion object {
        const val EXTRA_START_STREAMING = "start_streaming"
    }

    private val projectionLauncher = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val data = result.data
        if (result.resultCode == RESULT_OK && data != null) CaptureService.start(this, data)
    }
    private val permissionLauncher = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {}

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(SystemBarStyle.dark(android.graphics.Color.TRANSPARENT), SystemBarStyle.dark(android.graphics.Color.TRANSPARENT))
        // Look for a newer release at start and every 6 hours while the app runs; download it
        // in the background if allowed. Nothing installs without the user's tap.
        lifecycleScope.launch {
            while (true) {
                val st = app.headsetbridge.core.CoreBridge.settings
                app.headsetbridge.core.Updater.tick(applicationContext, st.checkUpdates.value, st.autoDownloadUpdates.value)
                kotlinx.coroutines.delay(60_000)
            }
        }
        val wanted = buildList {
            add(Manifest.permission.RECORD_AUDIO)
            if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
        }.filter { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
        if (wanted.isNotEmpty()) permissionLauncher.launch(wanted.toTypedArray())
        setContent {
            val look by CoreBridge.settings.look.collectAsStateWithLifecycle()
            HbTheme(look) {
                HomeScreen(onStartStreaming = ::startStreaming, onStopStreaming = { CaptureService.stop(this) })
                app.headsetbridge.ui.UpdateReadyPrompt()
            }
        }
        handleStartExtra(intent)
        // "Start streaming when the app opens": once the PC link is up, ask Android to capture.
        // Only on a fresh launch, so rotating the phone doesn't ask again.
        if (savedInstanceState == null && CoreBridge.settings.autoStream.value && !CoreBridge.streaming.value) {
            lifecycleScope.launch {
                val up = withTimeoutOrNull(10_000) { CoreBridge.state.first { it is ConnState.Connected } }
                if (up != null && !CoreBridge.streaming.value) startStreaming()
            }
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        // Clipboard reads are allowed only with focus (Android 10+).
        if (hasFocus) CoreBridge.sendClipboardIfNew(this)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleStartExtra(intent)
    }

    /** From the Quick Settings tile: start as soon as the PC link is up. */
    private fun handleStartExtra(intent: Intent?) {
        if (intent?.getBooleanExtra(EXTRA_START_STREAMING, false) != true) return
        intent.removeExtra(EXTRA_START_STREAMING)
        if (CoreBridge.streaming.value) return
        lifecycleScope.launch {
            val up = withTimeoutOrNull(8000) { CoreBridge.state.first { it is ConnState.Connected } }
            if (up != null) startStreaming() else Toast.makeText(this@MainActivity, "Can't reach your PC yet", Toast.LENGTH_SHORT).show()
        }
    }

    private fun startStreaming() {
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
            projectionLauncher.launch(getSystemService(MediaProjectionManager::class.java).createScreenCaptureIntent())
        } else {
            Toast.makeText(this, "Allow audio recording so the app can capture what your phone plays", Toast.LENGTH_LONG).show()
            permissionLauncher.launch(arrayOf(Manifest.permission.RECORD_AUDIO))
        }
    }
}
