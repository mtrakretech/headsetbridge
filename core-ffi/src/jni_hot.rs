//! `app.headsetbridge.core.NativeAudio.pushPcm(handle: Long, buf: ByteBuffer, frames: Int)`:
//! reads a direct ByteBuffer of interleaved stereo PCM16 LE without copying into the JVM heap.

use crate::HbSender;
use jni_sys::{JNIEnv, jclass, jint, jlong, jobject};

const CHANNELS: usize = 2;

/// # Safety
/// Called by the JVM. `handle` must come from `HbSender.native_handle()` of a live HbSender and
/// `buf` must be a direct ByteBuffer holding at least `frames * 4` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_app_headsetbridge_core_NativeAudio_pushPcm(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    buf: jobject,
    frames: jint,
) {
    if env.is_null() || buf.is_null() || handle == 0 || frames <= 0 {
        return;
    }
    let len = frames as usize * CHANNELS * 2;
    unsafe {
        let iface = &**env;
        let (addr_fn, cap_fn) = (iface.v1_4.GetDirectBufferAddress, iface.v1_4.GetDirectBufferCapacity);
        let addr = addr_fn(env, buf) as *const u8;
        let cap = cap_fn(env, buf);
        if addr.is_null() || cap < len as jlong {
            return;
        }
        let bytes = std::slice::from_raw_parts(addr, len);
        let sender = &*(handle as usize as *const HbSender);
        sender.push_pcm_le(bytes);
    }
}

/// `NativeAudio.pullPcm(handle: Long, buf: ByteBuffer, frames: Int): Boolean`: fills a direct
/// ByteBuffer with `frames` stereo PCM16 LE frames of PC audio; returns true if any is real audio.
///
/// # Safety
/// Same contract as `pushPcm`; the buffer must hold at least `frames * 4` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_app_headsetbridge_core_NativeAudio_pullPcm(
    env: *mut JNIEnv,
    _class: jclass,
    handle: jlong,
    buf: jobject,
    frames: jint,
) -> jni_sys::jboolean {
    if env.is_null() || buf.is_null() || handle == 0 || frames <= 0 {
        return false;
    }
    let len = frames as usize * CHANNELS * 2;
    unsafe {
        let iface = &**env;
        let (addr_fn, cap_fn) = (iface.v1_4.GetDirectBufferAddress, iface.v1_4.GetDirectBufferCapacity);
        let addr = addr_fn(env, buf) as *mut u8;
        let cap = cap_fn(env, buf);
        if addr.is_null() || cap < len as jlong {
            return false;
        }
        let bytes = std::slice::from_raw_parts_mut(addr, len);
        let sender = &*(handle as usize as *const HbSender);
        sender.pull_pcm_le(bytes)
    }
}
