package app.headsetbridge

import android.app.Application
import app.headsetbridge.core.CoreBridge

class HbApp : Application() {
    override fun onCreate() {
        super.onCreate()
        CoreBridge.init(this)
    }
}
