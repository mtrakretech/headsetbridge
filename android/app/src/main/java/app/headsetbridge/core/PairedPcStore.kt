package app.headsetbridge.core

import android.content.Context

data class PairedPc(val host: String, val port: Int, val fingerprintHex: String?)

/** The PC this phone streams to; the fingerprint pins it after the first approved pairing. */
class PairedPcStore(context: Context) {
    private val prefs = context.getSharedPreferences("paired_pc", Context.MODE_PRIVATE)

    fun load(): PairedPc? {
        val host = prefs.getString("host", null) ?: return null
        return PairedPc(host, prefs.getInt("port", DEFAULT_PORT), prefs.getString("fp", null))
    }

    /** Saving a different host/port forgets the old pin. */
    fun save(pc: PairedPc) {
        val old = load()
        val fp = pc.fingerprintHex ?: old?.fingerprintHex?.takeIf { old.host == pc.host && old.port == pc.port }
        prefs.edit().putString("host", pc.host).putInt("port", pc.port).putString("fp", fp).commit()
    }

    /** Same PC (recognised by its fingerprint) at a new address: keep the pin. */
    fun updateAddress(host: String, port: Int) {
        prefs.edit().putString("host", host).putInt("port", port).commit()
    }

    fun clear() {
        prefs.edit().clear().commit()
    }

    fun setFingerprint(hex: String) {
        prefs.edit().putString("fp", hex).commit()
    }

    companion object {
        const val DEFAULT_PORT = 47820
    }
}
