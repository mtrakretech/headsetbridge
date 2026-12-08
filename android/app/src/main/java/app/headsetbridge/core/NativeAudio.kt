package app.headsetbridge.core

import java.nio.ByteBuffer

/** JNI hot path into hb-core: one interleaved stereo PCM16 LE frame from a direct buffer. */
object NativeAudio {
    init {
        System.loadLibrary("hb_core_ffi")
    }

    @JvmStatic
    external fun pushPcm(handle: Long, buf: ByteBuffer, frames: Int)
}
