import AVFoundation
import Foundation
import MediaPlayer
import UIKit
import UserNotifications

struct FoundPc: Identifiable, Hashable {
    var id: String { key }
    /// The PC's fingerprint (stable across renames), or its service name on old PCs.
    let key: String
    /// The PC's own name.
    let name: String
    /// The full network service name (name + short id), saved by older versions.
    var serviceName: String = ""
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
    @Published var speakerVolume: Float = 0
    @Published var pcSound = false
    @Published var volume: Float = Shared.volume { didSet { Shared.volume = volume; sender?.setRemoteVolume(volume: volume) } }
    @Published var muted: Bool = Shared.muted { didSet { Shared.muted = muted; sender?.setRemoteMute(muted: muted) } }
    @Published var pcName: String? = Shared.pcKey.flatMap { Shared.pcNicknames[$0] } ?? Shared.pcName
    @Published var nicknames: [String: String] = Shared.pcNicknames { didSet { Shared.pcNicknames = nicknames } }
    @Published var hidden: Set<String> = Shared.hiddenPcs { didSet { Shared.hiddenPcs = hidden } }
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
    @Published var mode: Int = Shared.mode { didSet { Shared.mode = mode } }
    @Published var headsetOnly: Bool = Shared.headsetOnly { didSet { Shared.headsetOnly = headsetOnly } }
    @Published var pausePc: Bool = Shared.pausePc { didSet { Shared.pausePc = pausePc; sender?.setPausePcMedia(on: pausePc) } }
    /// Open Apple's broadcast sheet by itself once the PC is connected after the app opens.
    @Published var autoStart: Bool = UserDefaults.standard.object(forKey: "autoStartBroadcast") as? Bool ?? false {
        didSet { UserDefaults.standard.set(autoStart, forKey: "autoStartBroadcast") }
    }
    /// 0 Bars, 1 Equalizer, 2 Ribbon, 3 Dots, 4 Orb.
    @Published var wave: Int = UserDefaults.standard.integer(forKey: "waveStyle") {
        didSet { UserDefaults.standard.set(wave, forKey: "waveStyle") }
    }
    /// Counts up each time the app wants the broadcast button pressed for the user.
    @Published var startTick = 0
    private var autoStartDone = false
    @Published var autoReconnect: Bool = UserDefaults.standard.object(forKey: "autoReconnect") as? Bool ?? true {
        didSet { UserDefaults.standard.set(autoReconnect, forKey: "autoReconnect") }
    }
    private var dropTask: Task<Void, Never>?
    private var retryTask: Task<Void, Never>?
    private var wasLive = false
    private var lastBattery = Date.distantPast
    private var lastState: ConnState = .idle

    private(set) var sender: HbSender?
    /// Clipboard sync with the PC (text and pictures), while the app is open.
    @Published var clipSync: Bool = UserDefaults.standard.bool(forKey: "clipSync") { didSet { UserDefaults.standard.set(clipSync, forKey: "clipSync") } }
    /// The last clipboard text or picture size seen, so nothing is sent back and forth.
    var lastClip: String?
    @Published var lastClipShown: String?

    /// Sends the iPhone clipboard to the PC if it changed (called when the app comes to the front).
    func sendClipboardIfNew() {
        guard clipSync, let sender else { return }
        let pb = UIPasteboard.general
        if pb.hasStrings, let t = pb.string, !t.isEmpty, t != lastClip {
            lastClip = t
            lastClipShown = t
            sender.clipboard(text: t)
        } else if !pb.hasStrings, pb.hasImages, let img = pb.image, let png = img.pngData() {
            let key = "img:\(png.count)"
            guard key != lastClip else { return }
            lastClip = key
            lastClipShown = "Picture"
            let url = FileManager.default.temporaryDirectory.appendingPathComponent("clip-\(UUID().uuidString).png")
            if (try? png.write(to: url)) != nil {
                _ = sender.sendFile(path: url.path, name: "hb-clip-\(Int(Date().timeIntervalSince1970 * 1000)).png", deleteAfter: true)
            }
        }
    }

    func clipboardFromPc(_ text: String) {
        guard clipSync else { return }
        lastClip = text
        lastClipShown = text
        UIPasteboard.general.string = text
    }

    func clipboardImageFromPc(_ path: String) {
        defer { try? FileManager.default.removeItem(atPath: path) }
        guard clipSync, let img = UIImage(contentsOfFile: path) else { return }
        if let png = img.pngData() { lastClip = "img:\(png.count)" }
        lastClipShown = "Picture"
        UIPasteboard.general.image = img
    }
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
        // While the broadcast runs, the extension owns the connection to the PC; the app
        // steps aside (unless it plays PC sound) so the two never fight.
        if live != wasLive {
            wasLive = live
            if live {
                if !pcSound { sender?.disconnect() }
                if headsetOnly { SystemVolume.silence() }
            } else {
                SystemVolume.restore()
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
        speakerVolume = AVAudioSession.sharedInstance().outputVolume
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
        Shared.pcKey = pc.key
        pcName = displayName(pc)
        reconnect()
    }

    func connectByIp(_ text: String) {
        let parts = text.trimmingCharacters(in: .whitespaces).split(separator: ":")
        guard let host = parts.first.map(String.init), !host.isEmpty else { return }
        let port = parts.count > 1 ? UInt16(parts[1]) ?? Shared.defaultPort : Shared.defaultPort
        connect(FoundPc(key: "ip:\(host)", name: host, host: host, port: port))
    }

    /// Connects to the saved PC. Does nothing while a connection is already up or under way
    /// (unless forced by "Try again"), so repeated calls never tear down a good connection.
    func reconnect(force: Bool = false) {
        guard let host = Shared.host else { return }
        if live && !pcSound { return }
        if !force {
            switch state {
            case .connecting, .awaitingApproval, .connected: return
            default: break
            }
        }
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

    func disconnect() {
        retryTask?.cancel()
        setPcSound(false)
        sender?.disconnect()
        state = .idle
    }

    // MARK: Names and hiding

    func displayName(_ pc: FoundPc) -> String {
        if let n = nicknames[pc.key], !n.isEmpty { return n }
        return pc.name
    }

    func isChosen(_ pc: FoundPc) -> Bool { Shared.pcKey == pc.key }

    /// Your own name for a PC on this iPhone; empty goes back to the PC's name.
    func rename(_ pc: FoundPc, to name: String) {
        let n = String(name.trimmingCharacters(in: .whitespaces).prefix(40))
        nicknames[pc.key] = (n.isEmpty || n == pc.name) ? nil : n
        if isChosen(pc) { pcName = displayName(pc) }
    }

    func setHidden(_ pc: FoundPc, _ on: Bool) {
        if on { hidden.insert(pc.key) } else { hidden.remove(pc.key) }
    }

    func forget() {
        setPcSound(false)
        sender?.disconnect()
        Shared.host = nil
        Shared.fingerprint = nil
        Shared.pcName = nil
        Shared.pcKey = nil
        pcName = nil
        state = .idle
    }

    fileprivate func stateChanged(_ s: ConnState) {
        let before = lastState
        lastState = s
        // A short Wi-Fi hiccup should not flash "can't reach the PC": keep showing the
        // connection for a few seconds while the core reconnects, and only then say so.
        if case .disconnected = s, case .connected = before {
            dropTask?.cancel()
            dropTask = Task { @MainActor [weak self] in
                try? await Task.sleep(nanoseconds: 4_000_000_000)
                guard let self, !Task.isCancelled else { return }
                self.dropTask = nil
                if case .connected = self.lastState { return }
                self.state = self.lastState
                guard case .disconnected = self.lastState else { return }
                if !self.live { self.notify("Lost connection to your PC", "HeadsetBridge keeps trying to reconnect.") }
                self.scheduleRetry()
            }
            return
        }
        if case .connecting = s, case .connected = state, dropTask != nil { return }
        dropTask?.cancel()
        dropTask = nil
        state = s
        if case .disconnected = s { scheduleRetry() }
        if case .rejected = s { notify("Your PC refused this iPhone", "Pick the PC again on the PCs tab and approve it on the PC.") }
        if case .awaitingApproval(let code) = s { notify("Approve on your PC", "Code \(code)") }
        if case .connected = s, let fp = sender?.serverFingerprintHex() {
            Shared.fingerprint = fp
            sender?.setRemoteVolume(volume: volume)
            sender?.setRemoteMute(muted: muted)
            if !pausePc { sender?.setPausePcMedia(on: false) }
            if pcSound { sender?.requestPcAudio(on: true) }
            // Once per launch: ask for the broadcast sheet (iOS still needs the user's tap on "Start").
            if autoStart && !live && !autoStartDone {
                autoStartDone = true
                startTick += 1
            }
        }
    }

    /// Keeps trying every few seconds while the PC can't be reached.
    private func scheduleRetry() {
        guard autoReconnect else { return }
        retryTask?.cancel()
        retryTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            guard let self, !Task.isCancelled, case .disconnected = self.state else { return }
            self.reconnect()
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

    nonisolated func netServiceBrowser(_ b: NetServiceBrowser, didRemove s: NetService, moreComing: Bool) {
        // The PC stopped announcing (closed or left the network): drop its stale address.
        let name = s.name
        Task { @MainActor in found.removeAll { $0.serviceName == name } }
    }

    nonisolated func netServiceDidResolveAddress(_ s: NetService) {
        // Prefer the PC's IPv4 address: it always works, and the broadcast extension then
        // needs no name lookup. Fall back to the .local name.
        let ip = s.addresses?.compactMap(Model.ipv4).first
        Task { @MainActor in
            guard let host = ip ?? s.hostName?.trimmingCharacters(in: CharacterSet(charactersIn: ".")) else { return }
            let txt = s.txtRecordData().map { NetService.dictionary(fromTXTRecord: $0) } ?? [:]
            let str = { (k: String) in txt[k].flatMap { String(data: $0, encoding: .utf8) }.flatMap { $0.isEmpty ? nil : $0 } }
            let pc = FoundPc(key: str("fp") ?? s.name, name: str("name") ?? s.name, serviceName: s.name, host: host, port: UInt16(s.port))
            // One row per PC: a fresh answer replaces its old address.
            found.removeAll { $0.key == pc.key || $0.serviceName == pc.serviceName }
            found.append(pc)
            // Older versions saved only the service name: remember this PC's stable key.
            if Shared.pcKey == nil, let saved = Shared.pcName, saved == pc.serviceName || saved == pc.name {
                Shared.pcKey = pc.key
                Shared.pcName = pc.name
            }
            if Shared.pcKey == pc.key { pcName = displayName(pc) }
            // The saved PC moved to a new address: follow it.
            if Shared.pcKey == pc.key, Shared.host != pc.host {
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
    // iOS gives apps no access to other apps' notifications, so there is nothing to clear or answer.
    func onDismissNotify(id: String) {}
    func onReplyNotify(id: String, text: String) {}
    // Works while the app is open (iOS allows the pasteboard only then).
    func onClipboard(text: String) { Task { @MainActor in model?.clipboardFromPc(text) } }
    // iOS doesn't let apps send SMS without the user tapping Send.
    func onSendSms(id: UInt64, to: String, text: String) {
        Task { @MainActor in model?.sender?.smsResult(id: id, error: "iPhone can't send texts for the PC") }
    }
    // Files need the app in front; the broadcast extension can't save them. Not offered on iOS yet.
    func onFileEvent(id: UInt64, outgoing: Bool, name: String, done: UInt64, size: UInt64, savedPath: String?, error: String?) {
        guard let p = savedPath else { return }
        if !outgoing && name.hasPrefix("hb-clip-") {
            Task { @MainActor in model?.clipboardImageFromPc(p) }
        } else {
            try? FileManager.default.removeItem(atPath: p)
        }
    }
    /// "Find my phone": a time-sensitive alert with sound (iOS doesn't let apps ring through silent mode).
    func onFindPhone(on: Bool) {
        let center = UNUserNotificationCenter.current()
        guard on else {
            center.removeDeliveredNotifications(withIdentifiers: ["hb-find"])
            return
        }
        let c = UNMutableNotificationContent()
        c.title = "Your PC is looking for this iPhone"
        c.body = "Tap to open HeadsetBridge."
        c.sound = .defaultCritical
        c.interruptionLevel = .timeSensitive
        center.add(UNNotificationRequest(identifier: "hb-find", content: c, trigger: nil))
    }
}

/// The iPhone's own media volume. Apple offers no API to set it, only the system volume
/// slider, so we use that: turned down while streaming (the broadcast still captures the
/// sound at full level, so the headset is unaffected), and put back afterwards.
@MainActor
enum SystemVolume {
    // Must sit inside the window and be laid out, or iOS ignores the slider: a 1-point,
    // nearly transparent view in the top-left corner.
    private static let view: MPVolumeView = {
        let v = MPVolumeView(frame: CGRect(x: 0, y: 0, width: 1, height: 1))
        v.alpha = 0.0001
        v.isUserInteractionEnabled = false
        return v
    }()
    private static var slider: UISlider? { view.subviews.compactMap { $0 as? UISlider }.first }

    static func attach() {
        guard view.superview == nil,
              let w = UIApplication.shared.connectedScenes.compactMap({ ($0 as? UIWindowScene)?.keyWindow }).first else { return }
        w.addSubview(view)
    }

    /// The iPhone's speaker volume right now (0–1).
    static var current: Float { AVAudioSession.sharedInstance().outputVolume }

    static func silence() {
        attach()
        let now = current
        if now > 0 && Shared.savedVolume < 0 { Shared.savedVolume = now }
        set(0)
    }

    static func restore() {
        let v = Shared.savedVolume
        guard v > 0 else { return }
        Shared.savedVolume = -1
        attach()
        set(v)
    }

    // Tried a few times: right after the view joins the window its slider isn't ready yet.
    private static func set(_ v: Float) {
        for delay in [0.05, 0.3, 0.8] {
            DispatchQueue.main.asyncAfter(deadline: .now() + delay) {
                guard let s = slider, abs(current - v) > 0.01 else { return }
                s.setValue(v, animated: false)
                s.sendActions(for: .valueChanged)
                s.sendActions(for: .touchUpInside)
            }
        }
    }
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
