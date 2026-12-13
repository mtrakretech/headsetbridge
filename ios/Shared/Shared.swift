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
    /// Stable id of the chosen PC (its certificate fingerprint from the network announcement);
    /// stays the same when the PC is renamed. Older versions saved only `pcName`.
    static var pcKey: String? {
        get { defaults.string(forKey: "pcKey") }
        set { defaults.set(newValue, forKey: "pcKey") }
    }
    /// Your own names for PCs, by `pcKey`.
    static var pcNicknames: [String: String] {
        get { defaults.dictionary(forKey: "pcNicknames") as? [String: String] ?? [:] }
        set { defaults.set(newValue, forKey: "pcNicknames") }
    }
    /// PCs hidden from the list, by `pcKey`.
    static var hiddenPcs: Set<String> {
        get { Set(defaults.stringArray(forKey: "hiddenPcs") ?? []) }
        set { defaults.set(Array(newValue), forKey: "hiddenPcs") }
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
    /// Set by the extension from Start Broadcast until it ends. The extension also refreshes
    /// liveAt every half second, even in silence, so the app never mistakes a quiet moment
    /// for the end of the broadcast (that used to make the app and the extension fight over
    /// the connection: "connected", then "can't connect", then reconnect).
    static var broadcasting: Bool {
        get { defaults.bool(forKey: "broadcasting") }
        set { defaults.set(newValue, forKey: "broadcasting") }
    }
    static var isLive: Bool { broadcasting && Date().timeIntervalSince1970 - liveAt < 6 }

    /// Stream mode: 0 low latency, 1 balanced, 2 stable (for weak Wi-Fi).
    static var mode: Int {
        get { defaults.object(forKey: "mode") as? Int ?? 1 }
        set { defaults.set(newValue, forKey: "mode") }
    }
    /// Turn the iPhone's own speaker down while streaming, so sound comes only from the headset.
    static var headsetOnly: Bool {
        get { defaults.object(forKey: "headsetOnly") as? Bool ?? true }
        set { defaults.set(newValue, forKey: "headsetOnly") }
    }
    /// Pause the PC's own music and videos while the iPhone's sound plays on it.
    static var pausePc: Bool {
        get { defaults.object(forKey: "pausePc") as? Bool ?? true }
        set { defaults.set(newValue, forKey: "pausePc") }
    }
    /// The iPhone volume before we turned it down, restored when the broadcast ends.
    static var savedVolume: Float {
        get { defaults.object(forKey: "savedVolume") as? Float ?? -1 }
        set { defaults.set(newValue, forKey: "savedVolume") }
    }
}

extension UInt16 {
    var nonZero: UInt16? { self == 0 ? nil : self }
}
