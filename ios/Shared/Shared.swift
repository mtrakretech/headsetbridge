import Foundation

/// Settings and pairing shared by the app and the broadcast extension (App Group).
enum Shared {
    static let group = "group.app.headsetbridge"
    static let defaultPort: UInt16 = 47820
    static let broadcastId = "app.headsetbridge.ios.broadcast"

    static var defaults: UserDefaults { UserDefaults(suiteName: group) ?? .standard }

    /// Folder for the device identity: the same for app and extension, so the PC sees one phone.
    static var dataDir: String {
        let url = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)
            ?? FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let dir = url.appendingPathComponent("core", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.path
    }

    static var host: String? {
        get { defaults.string(forKey: "host") }
        set { defaults.set(newValue, forKey: "host") }
    }
    static var port: UInt16 {
        get { UInt16(defaults.integer(forKey: "port")).nonZero ?? defaultPort }
        set { defaults.set(Int(newValue), forKey: "port") }
    }
    static var fingerprint: String? {
        get { defaults.string(forKey: "fp") }
        set { defaults.set(newValue, forKey: "fp") }
    }
    static var pcName: String? {
        get { defaults.string(forKey: "pcName") }
        set { defaults.set(newValue, forKey: "pcName") }
    }
    /// Volume on the PC for this phone, 0–4 (400%).
    static var volume: Float {
        get { defaults.object(forKey: "volume") as? Float ?? 1 }
        set { defaults.set(newValue, forKey: "volume") }
    }
    static var muted: Bool {
        get { defaults.bool(forKey: "muted") }
        set { defaults.set(newValue, forKey: "muted") }
    }
    /// Written by the extension while broadcasting: level 0–1 and round-trip ms, for the app's wave.
    static var liveLevel: Float {
        get { defaults.float(forKey: "liveLevel") }
        set { defaults.set(newValue, forKey: "liveLevel") }
    }
    static var liveRtt: Float {
        get { defaults.float(forKey: "liveRtt") }
        set { defaults.set(newValue, forKey: "liveRtt") }
    }
    static var liveAt: Double {
        get { defaults.double(forKey: "liveAt") }
        set { defaults.set(newValue, forKey: "liveAt") }
    }
    /// The extension refreshes liveAt every half second while the broadcast runs, also in
    /// silence, so the app never mistakes a quiet moment for the end of the broadcast.
    static var isLive: Bool { Date().timeIntervalSince1970 - liveAt < 3 }
    /// Whether the broadcast's own link to the PC is up (written by the extension).
    static var liveConnected: Bool {
        get { defaults.bool(forKey: "liveConnected") }
        set { defaults.set(newValue, forKey: "liveConnected") }
    }
    /// 0 = low delay, 1 = balanced, 2 = most stable.
    static var mode: Int {
        get { defaults.object(forKey: "mode") as? Int ?? 1 }
        set { defaults.set(newValue, forKey: "mode") }
    }
    static var latencyMode: LatencyMode { mode == 0 ? .low : mode == 2 ? .stable : .balanced }
}

extension UInt16 {
    var nonZero: UInt16? { self == 0 ? nil : self }
}
