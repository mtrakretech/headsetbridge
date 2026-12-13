import AVFoundation
import Foundation
import UIKit
import UserNotifications

struct FoundPc: Identifiable, Hashable {
    var id: String { name }
    let name: String
    let host: String
    let port: UInt16
}

/// App-side state: pairing with the PC, the PC list, "PC sound on iPhone", and the live view
/// of the broadcast that the extension runs.
@MainActor
final class Model: NSObject, ObservableObject {
    @Published var state: ConnState = .idle
    @Published var found: [FoundPc] = []
    @Published var level: Float = 0
    @Published var rtt: Float = 0
    @Published var live = false
    @Published var pcSound = false
    @Published var volume: Float = Shared.volume { didSet { Shared.volume = volume; sender?.setRemoteVolume(volume: volume) } }
    @Published var muted: Bool = Shared.muted { didSet { Shared.muted = muted; sender?.setRemoteMute(muted: muted) } }
    @Published var pcName: String? = Shared.pcName
    @Published var mode: Int = Shared.mode { didSet { Shared.mode = mode } }
    @Published var autoReconnect: Bool = UserDefaults.standard.object(forKey: "autoReconnect") as? Bool ?? true {
        didSet { UserDefaults.standard.set(autoReconnect, forKey: "autoReconnect") }
    }
    @Published var liveConnected = false
    @Published var error: String?
    // What the PC's media player shows, and its volume (from the PC).
    @Published var pcTitle = ""
    @Published var pcArtist = ""
    @Published var pcApp = ""
    @Published var pcIsPlaying = false
    @Published var pcPosition: UInt64 = 0
    @Published var pcLength: UInt64 = 0
    @Published var pcVolume: Float = 1
    @Published var pcMuted = false
    private var wasLive = false
    private var lastBattery = Date.distantPast
    private var lastState: ConnState = .idle

    private var sender: HbSender?
    private var browser: NetServiceBrowser?
    private var resolving: [NetService] = []
    private var timer: Timer?
    private let player = PcPlayer()

    override init() {
        super.init()
        timer = Timer.scheduledTimer(withTimeInterval: 0.06, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.tick() }
        }
    }

    private func tick() {
        live = Shared.isLive
        liveConnected = Shared.liveConnected
        // While the broadcast runs, the extension owns the connection to the PC; the app
        // steps aside (unless it plays PC sound) so the two never fight over the same phone.
        if live != wasLive {
            wasLive = live
            if live {
                if !pcSound { sender?.disconnect(); state = .idle }
            } else if autoReconnect {
                reconnect()
            }
        }
        if connected, Date().timeIntervalSince(lastBattery) > 60 {
            lastBattery = Date()
            UIDevice.current.isBatteryMonitoringEnabled = true
            let lvl = UIDevice.current.batteryLevel
            if lvl >= 0 {
                let st = UIDevice.current.batteryState
                sender?.battery(percent: UInt8(lvl * 100), charging: st == .charging || st == .full)
            }
        }
        level = live ? Shared.liveLevel : (sender?.level() ?? 0)
        rtt = live ? Shared.liveRtt : (sender?.stats().rttMs ?? 0)
    }

    // MARK: Discovery

    func startDiscovery() {
        browser?.stop()
        found = []
        let b = NetServiceBrowser()
        b.delegate = self
        b.searchForServices(ofType: "_headsetbridge._udp.", inDomain: "local.")
        browser = b
    }

    // MARK: Pairing / connection

    func connect(_ pc: FoundPc) {
        if Shared.host != pc.host || Shared.port != pc.port { Shared.fingerprint = nil }
        Shared.host = pc.host
        Shared.port = pc.port
        Shared.pcName = pc.name
        pcName = pc.name
        reconnect()
    }

    func connectByIp(_ text: String) {
        let parts = text.trimmingCharacters(in: .whitespaces).split(separator: ":")
        guard let host = parts.first.map(String.init), !host.isEmpty else { return }
        let port = parts.count > 1 ? UInt16(parts[1]) ?? Shared.defaultPort : Shared.defaultPort
        connect(FoundPc(name: host, host: host, port: port))
    }

    func reconnect() {
        guard let host = Shared.host else { return }
        if case .rejected = state { Shared.fingerprint = nil }
        error = nil
        do {
            if sender == nil {
                let s = try HbSender(dataDir: Shared.dataDir, deviceName: UIDevice.current.name)
                s.setListener(listener: Listener(model: self))
                sender = s
            }
            try sender?.connect(host: host, port: Shared.port, pinnedFingerprintHex: Shared.fingerprint)
        } catch {
            self.error = "Couldn't connect: \(error.localizedDescription)"
        }
    }

    func forget() {
        setPcSound(false)
        sender?.disconnect()
        Shared.host = nil
        Shared.fingerprint = nil
        Shared.pcName = nil
        pcName = nil
        state = .idle
    }

    fileprivate func stateChanged(_ s: ConnState) {
        let before = lastState
        lastState = s
        state = s
        // While the broadcast runs the app has stepped aside on purpose: its own link dropping is
        // not news, and showing it is what made the screen flip between "connected" and "can't connect".
        if live && !pcSound { return }
        if case .connected = before, case .disconnected = s { notify("Lost connection to your PC", "HeadsetBridge keeps trying to reconnect.") }
        if case .rejected = s { notify("Your PC refused this iPhone", "Pick the PC again on the PCs tab and approve it on the PC.") }
        if case .awaitingApproval(let code) = s { notify("Approve on your PC", "Code \(code)") }
        if case .connected = s, let fp = sender?.serverFingerprintHex() {
            Shared.fingerprint = fp
            sender?.setRemoteVolume(volume: volume)
            sender?.setRemoteMute(muted: muted)
            if pcSound { sender?.requestPcAudio(on: true) }
        }
    }

    // MARK: PC media and volume

    func pcMedia(_ cmd: MediaCmd) { sender?.mediaCommand(cmd: cmd) }
    func setPcVolume(_ v: Float) { pcVolume = v; sender?.setPcVolume(level: v) }

    fileprivate func nowPlaying(app: String, title: String, artist: String, playing: Bool) {
        pcApp = app; pcTitle = title; pcArtist = artist; pcIsPlaying = playing
    }
    fileprivate func progress(_ pos: UInt64, _ len: UInt64) { pcPosition = pos; pcLength = len }
    fileprivate func volume(_ level: Float, _ muted: Bool) { pcVolume = level; pcMuted = muted }

    // MARK: Notifications (connection problems, approval needed)

    func askNotifications() {
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge]) { _, _ in }
    }

    private func notify(_ title: String, _ body: String) {
        guard UIApplication.shared.applicationState != .active else { return }
        let c = UNMutableNotificationContent()
        c.title = title
        c.body = body
        c.sound = .default
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: "hb-state", content: c, trigger: nil))
    }

    // MARK: PC sound on iPhone

    func setPcSound(_ on: Bool) {
        pcSound = on
        sender?.requestPcAudio(on: on)
        if on, let sender { player.start(sender) } else { player.stop() }
    }

    var connected: Bool { if case .connected = state { return true } else { return false } }
}

extension Model: NetServiceBrowserDelegate, NetServiceDelegate {
    nonisolated func netServiceBrowser(_ b: NetServiceBrowser, didFind s: NetService, moreComing: Bool) {
        Task { @MainActor in
            s.delegate = self
            resolving.append(s)
            s.resolve(withTimeout: 5)
        }
    }

    nonisolated func netServiceDidResolveAddress(_ s: NetService) {
        // Prefer the PC's IPv4 address: it always works, and the broadcast extension then
        // needs no name lookup. Fall back to the .local name.
        let ip = s.addresses?.compactMap(Model.ipv4).first
        Task { @MainActor in
            guard let host = ip ?? s.hostName?.trimmingCharacters(in: CharacterSet(charactersIn: ".")) else { return }
            let pc = FoundPc(name: s.name, host: host, port: UInt16(s.port))
            found.removeAll { $0.name == pc.name }
            found.append(pc)
            // The saved PC moved to a new address: follow it.
            if pc.name == Shared.pcName, Shared.host != pc.host {
                Shared.host = pc.host
                Shared.port = pc.port
                reconnect()
            }
            resolving.removeAll { $0 == s }
        }
    }
}

extension Model {
    nonisolated static func ipv4(_ data: Data) -> String? {
        data.withUnsafeBytes { raw -> String? in
            guard raw.count >= MemoryLayout<sockaddr_in>.size else { return nil }
            let sa = raw.load(as: sockaddr_in.self)
            guard sa.sin_family == sa_family_t(AF_INET) else { return nil }
            var addr = sa.sin_addr
            var buf = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
            guard inet_ntop(AF_INET, &addr, &buf, socklen_t(INET_ADDRSTRLEN)) != nil else { return nil }
            return String(cString: buf)
        }
    }

    /// Words for the current connection state, shown on both tabs.
    var statusText: String {
        switch state {
        case .idle: return pcName == nil ? "No PC chosen" : "Not connected"
        case .connecting: return "Connecting…"
        case .awaitingApproval: return "Approve this iPhone on your PC"
        case .connected: return "Connected"
        case .disconnected: return "Can't reach the PC — retrying"
        case .rejected: return "The PC refused this iPhone"
        }
    }
}

/// Bridges core callbacks (any thread) to the main actor.
private final class Listener: HbListener, @unchecked Sendable {
    weak var model: Model?
    init(model: Model) { self.model = model }
    func onStateChanged(state: ConnState) { Task { @MainActor in model?.stateChanged(state) } }
    func onPcAudio(playing: Bool) {}
    func onMediaCommand(cmd: MediaCmd) {}
    func onPcStream(active: Bool) {}

    func onPcNowPlaying(app: String, title: String, artist: String, playing: Bool) {
        Task { @MainActor in model?.nowPlaying(app: app, title: title, artist: artist, playing: playing) }
    }
    func onPcProgress(positionMs: UInt64, lengthMs: UInt64) { Task { @MainActor in model?.progress(positionMs, lengthMs) } }
    func onPcVolume(level: Float, muted: Bool) { Task { @MainActor in model?.volume(level, muted) } }
}

/// Plays the PC's sound on the iPhone (keeps running in the background: audio background mode).
final class PcPlayer {
    private var engine: AVAudioEngine?

    func start(_ sender: HbSender) {
        stop()
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.playback, options: [.mixWithOthers])
        try? session.setActive(true)
        let fmt = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 48_000, channels: 2, interleaved: false)!
        let node = AVAudioSourceNode(format: fmt) { _, _, frames, abl in
            let pcm = sender.pullPcm(samples: UInt32(frames) * 2)
            let bufs = UnsafeMutableAudioBufferListPointer(abl)
            for c in 0..<min(2, bufs.count) {
                guard let d = bufs[c].mData?.assumingMemoryBound(to: Float.self) else { continue }
                for i in 0..<Int(frames) { d[i] = Float(pcm[i * 2 + c]) / 32768 }
            }
            return noErr
        }
        let e = AVAudioEngine()
        e.attach(node)
        e.connect(node, to: e.mainMixerNode, format: fmt)
        try? e.start()
        engine = e
    }

    func stop() {
        engine?.stop()
        engine = nil
    }
}
