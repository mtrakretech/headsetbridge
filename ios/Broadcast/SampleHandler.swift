import AVFoundation
import ReplayKit
import UIKit

/// Screen-broadcast extension: takes the iPhone's app sound (not the mic, not the screen),
/// converts it to 48 kHz stereo 16-bit, and streams it to the paired PC through the Rust core.
/// Extensions get ~50 MB of memory, so nothing here buffers more than a few frames.
final class SampleHandler: RPBroadcastSampleHandler {
    private var sender: HbSender?
    private var converter: AVAudioConverter?
    private var converterIn: AVAudioFormat?
    private let out = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 48_000, channels: 2, interleaved: true)!
    private var pending: [Int16] = []
    private var frame = 1920
    private let queue = DispatchQueue(label: "hb.broadcast")
    private var lastPublish = Date.distantPast
    private var heartbeat: DispatchSourceTimer?
    private var mode: LatencyMode { [LatencyMode.low, .balanced, .stable][min(2, max(0, Shared.mode))] }

    override func broadcastStarted(withSetupInfo setupInfo: [String: NSObject]?) {
        guard let host = Shared.host else {
            finish("Open HeadsetBridge and pick your PC first.")
            return
        }
        do {
            let s = try HbSender(dataDir: Shared.dataDir, deviceName: UIDevice.current.name)
            try s.connect(host: host, port: Shared.port, pinnedFingerprintHex: Shared.fingerprint)
            frame = Int(s.frameSamples(mode: mode))
            s.startStream(mode: mode)
            s.setRemoteVolume(volume: Shared.volume)
            s.setRemoteMute(muted: Shared.muted)
            if !Shared.pausePc { s.setPausePcMedia(on: false) }
            sender = s
            Shared.broadcasting = true
            Shared.liveAt = Date().timeIntervalSince1970
            startHeartbeat()
        } catch {
            finish("Couldn't reach your PC: \(error.localizedDescription)")
        }
    }

    override func broadcastFinished() {
        heartbeat?.cancel()
        heartbeat = nil
        Shared.broadcasting = false
        queue.sync {
            sender?.stopStream()
            sender?.disconnect()
            sender = nil
        }
        Shared.liveAt = 0
    }

    override func processSampleBuffer(_ buffer: CMSampleBuffer, with type: RPSampleBufferType) {
        guard type == .audioApp else { return }
        queue.sync { handle(buffer) }
    }

    /// Tells the app "still broadcasting" twice a second, also while nothing is playing.
    private func startHeartbeat() {
        let t = DispatchSource.makeTimerSource(queue: queue)
        t.schedule(deadline: .now(), repeating: 0.5)
        t.setEventHandler { [weak self] in
            guard let sender = self?.sender else { return }
            Shared.liveAt = Date().timeIntervalSince1970
            Shared.liveRtt = sender.stats().rttMs
        }
        t.resume()
        heartbeat = t
    }

    private func finish(_ why: String) {
        finishBroadcastWithError(NSError(domain: "HeadsetBridge", code: 1, userInfo: [NSLocalizedDescriptionKey: why]))
    }

    private func handle(_ buffer: CMSampleBuffer) {
        guard let sender, let desc = CMSampleBufferGetFormatDescription(buffer),
              let asbd = CMAudioFormatDescriptionGetStreamBasicDescription(desc) else { return }
        var inAsbd = asbd.pointee
        // Some iPhones hand app audio over as big-endian 16-bit: describe it as native and
        // swap the bytes after copying.
        let bigEndian = inAsbd.mFormatFlags & kAudioFormatFlagIsBigEndian != 0
        if bigEndian { inAsbd.mFormatFlags &= ~kAudioFormatFlagIsBigEndian }
        guard let inFormat = AVAudioFormat(streamDescription: &inAsbd) else { return }
        if converterIn != inFormat {
            converter = AVAudioConverter(from: inFormat, to: out)
            converterIn = inFormat
        }
        guard let converter else { return }
        let count = AVAudioFrameCount(CMSampleBufferGetNumSamples(buffer))
        guard count > 0, let inBuf = AVAudioPCMBuffer(pcmFormat: inFormat, frameCapacity: count) else { return }
        inBuf.frameLength = count
        let ok = CMSampleBufferCopyPCMDataIntoAudioBufferList(buffer, at: 0, frameCount: Int32(count), into: inBuf.mutableAudioBufferList)
        guard ok == noErr else { return }
        if bigEndian && inAsbd.mBitsPerChannel == 16 {
            for b in UnsafeMutableAudioBufferListPointer(inBuf.mutableAudioBufferList) {
                guard let d = b.mData?.assumingMemoryBound(to: UInt16.self) else { continue }
                for i in 0..<Int(b.mDataByteSize) / 2 { d[i] = d[i].byteSwapped }
            }
        }
        let cap = AVAudioFrameCount(Double(count) * 48_000 / inFormat.sampleRate) + 32
        guard let outBuf = AVAudioPCMBuffer(pcmFormat: out, frameCapacity: cap) else { return }
        var fed = false
        var err: NSError?
        converter.convert(to: outBuf, error: &err) { _, status in
            if fed { status.pointee = .noDataNow; return nil }
            fed = true
            status.pointee = .haveData
            return inBuf
        }
        guard err == nil, let p = outBuf.int16ChannelData?[0] else { return }
        pending.append(contentsOf: UnsafeBufferPointer(start: p, count: Int(outBuf.frameLength) * 2))
        while pending.count >= frame {
            sender.pushPcm(pcm: Array(pending[0..<frame]))
            pending.removeFirst(frame)
        }
        if Date().timeIntervalSince(lastPublish) > 0.1 {
            lastPublish = Date()
            Shared.liveLevel = sender.level()
            Shared.liveRtt = sender.stats().rttMs
            Shared.liveAt = Date().timeIntervalSince1970
        }
    }
}
