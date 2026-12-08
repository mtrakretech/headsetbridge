package app.headsetbridge.core

import java.nio.ByteBuffer

/** JNI hot path into hb-core: one interleaved stereo PCM16 LE frame from a direct buffer. */
object NativeAudio {
    init {
        System.loadLibrary("hb_core_ffi")
    }

    @JvmStatic
    external fun pushPcm(handle: Long, buf: ByteBuffer, frames: Int)

    /** Fills [buf] with [frames] stereo PCM16 LE frames of PC audio; true if any is real audio. */
    @JvmStatic
    external fun pullPcm(handle: Long, buf: ByteBuffer, frames: Int): Boolean
}
