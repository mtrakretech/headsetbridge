import ReplayKit
import SwiftUI

@main
struct HeadsetBridgeApp: App {
    @StateObject private var model = Model()
    var body: some Scene {
        WindowGroup {
            TabView {
                StreamTab().tabItem { Label("Stream", systemImage: "waveform") }
                PcsTab().tabItem { Label("PCs", systemImage: "desktopcomputer") }
                SettingsTab().tabItem { Label("Settings", systemImage: "gearshape") }
            }
            .environmentObject(model)
            .onAppear {
                model.startDiscovery()
                model.reconnect()
                model.askNotifications()
            }
            .onReceive(NotificationCenter.default.publisher(for: UIApplication.willEnterForegroundNotification)) { _ in
                model.startDiscovery()
                if !model.connected { model.reconnect() }
            }
        }
    }
}

/// Apple's "Start Broadcast" button, preset to our extension (only shows our app's sound option).
struct BroadcastButton: UIViewRepresentable {
    func makeUIView(context: Context) -> RPSystemBroadcastPickerView {
        let v = RPSystemBroadcastPickerView(frame: CGRect(x: 0, y: 0, width: 96, height: 96))
        v.preferredExtension = Shared.broadcastId
        v.showsMicrophoneButton = false
        // Apple's own icon is hidden: the button stays as an invisible, full-size tap area,
        // and SwiftUI draws our centered headphones under it.
        for b in v.subviews.compactMap({ $0 as? UIButton }) {
            b.setImage(UIImage(), for: .normal)
            b.frame = v.bounds
            b.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        }
        return v
    }
    func updateUIView(_ v: RPSystemBroadcastPickerView, context: Context) {}
}

struct SoundWave: View {
    let level: Float
    @State private var bars = Array(repeating: CGFloat(0.05), count: 32)
    private let tick = Timer.publish(every: 0.06, on: .main, in: .common).autoconnect()
    var body: some View {
        HStack(alignment: .center, spacing: 3) {
            ForEach(bars.indices, id: \.self) { i in
                Capsule().fill(Color.accentColor.opacity(0.85)).frame(width: 4, height: 6 + bars[i] * 54)
            }
        }
        .frame(height: 60)
        .onReceive(tick) { _ in
            bars.removeFirst()
            let l = CGFloat(min(1, level * 1.6))
            bars.append(l < 0.01 ? 0.03 : l * CGFloat.random(in: 0.45...1))
        }
        .animation(.linear(duration: 0.06), value: bars)
    }
}

struct StreamTab: View {
    @EnvironmentObject var m: Model
    var body: some View {
        VStack(spacing: 18) {
            Spacer()
            if m.live { SoundWave(level: m.level) }
            ZStack {
                Circle().fill(m.live ? Color.green : Color.accentColor).frame(width: 150, height: 150)
                Image(systemName: m.live ? "stop.fill" : "headphones")
                    .font(.system(size: 64, weight: .semibold))
                    .foregroundStyle(.white)
                    .frame(width: 150, height: 150, alignment: .center)
                    .allowsHitTesting(false)
                BroadcastButton().frame(width: 150, height: 150).clipShape(Circle())
            }
            Text(title).font(.title2.bold()).multilineTextAlignment(.center)
            Text(subtitle).font(.subheadline).foregroundStyle(.secondary).multilineTextAlignment(.center).padding(.horizontal)
            if m.live {
                Label(m.liveConnected ? "Sending to your PC" : "Reconnecting to your PC…", systemImage: m.liveConnected ? "checkmark.circle.fill" : "arrow.triangle.2.circlepath")
                    .font(.footnote.weight(.medium)).foregroundStyle(m.liveConnected ? .green : .orange)
            } else if m.pcName != nil {
                Label(m.statusText, systemImage: m.connected ? "checkmark.circle.fill" : "exclamationmark.circle")
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(m.connected ? .green : .orange)
            }
            if case .awaitingApproval(let code) = m.state {
                Text("Code on your PC: \(code)").font(.title3.monospaced().bold())
            }
            HStack {
                if m.connected || m.live { Chip(text: "Wi-Fi") }
                Chip(text: ["Low delay", "Balanced", "Most stable"][min(2, max(0, m.mode))])
                if m.rtt > 0 { Chip(text: String(format: "%.0f ms", m.rtt)) }
                if m.muted { Chip(text: "Muted on PC") }
                if m.pcSound { Chip(text: "PC sound on iPhone") }
            }
            if m.live {
                Label("Turn the iPhone's volume all the way down: the PC still gets full sound, so you only hear it in your headset.", systemImage: "speaker.slash")
                    .font(.footnote).foregroundStyle(.secondary).padding(.horizontal)
            }
            if m.connected || m.live { PcCard() }
            Spacer()
        }
        .padding()
    }
    var title: String {
        if m.live { return "Playing on \(m.pcName ?? "your PC")" }
        if m.pcName == nil { return "Pick your PC first" }
        return "Tap to send your sound"
    }
    var subtitle: String {
        if m.live { return "Tap the button again, then Stop Broadcast, to end." }
        if m.pcName == nil { return "Go to the PCs tab and choose the computer running HeadsetBridge." }
        return "Tap the button, then Start Broadcast. Only sound is sent, never your screen."
    }
}

/// What's playing on the PC, with play/pause/skip and the PC's volume.
struct PcCard: View {
    @EnvironmentObject var m: Model
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Image(systemName: "desktopcomputer")
                Text(m.pcTitle.isEmpty ? "Nothing playing on the PC" : m.pcTitle).font(.headline).lineLimit(1)
                Spacer()
            }
            if !m.pcArtist.isEmpty { Text(m.pcArtist).font(.subheadline).foregroundStyle(.secondary).lineLimit(1) }
            if m.pcLength > 0 {
                ProgressView(value: Double(min(m.pcPosition, m.pcLength)), total: Double(m.pcLength))
            }
            HStack(spacing: 36) {
                Spacer()
                Button { m.pcMedia(.previous) } label: { Image(systemName: "backward.fill") }
                Button { m.pcMedia(.playPause) } label: { Image(systemName: m.pcIsPlaying ? "pause.fill" : "play.fill").font(.title) }
                Button { m.pcMedia(.next) } label: { Image(systemName: "forward.fill") }
                Spacer()
            }
            .font(.title2)
            HStack {
                Image(systemName: m.pcMuted ? "speaker.slash.fill" : "speaker.fill")
                Slider(value: Binding(get: { m.pcVolume }, set: { m.setPcVolume($0) }), in: 0...1)
                Image(systemName: "speaker.wave.3.fill")
            }
            .foregroundStyle(.secondary)
        }
        .padding()
        .background(RoundedRectangle(cornerRadius: 16).fill(Color.secondary.opacity(0.12)))
        .padding(.horizontal)
    }
}

struct Chip: View {
    let text: String
    var body: some View {
        Text(text).font(.caption.weight(.medium)).padding(.horizontal, 10).padding(.vertical, 5)
            .background(Capsule().fill(Color.secondary.opacity(0.15)))
    }
}

struct PcsTab: View {
    @EnvironmentObject var m: Model
    @State private var ip = ""
    var body: some View {
        NavigationStack {
            List {
                if let name = m.pcName {
                    Section("Your PC") {
                        HStack {
                            Text(name).font(.headline)
                            Spacer()
                            Text(m.statusText).foregroundStyle(.secondary).multilineTextAlignment(.trailing)
                        }
                        if case .awaitingApproval(let code) = m.state {
                            Text("On your PC, approve this iPhone. Code: \(code)").font(.title3.monospaced())
                        }
                        if !m.connected { Button("Try again") { m.reconnect() } }
                        Button("Forget this PC", role: .destructive) { m.forget() }
                    }
                }
                Section("PCs on this Wi-Fi") {
                    if m.found.isEmpty {
                        Text("Looking… HeadsetBridge must be running on your PC, on the same Wi-Fi. If nothing appears, allow Local Network for HeadsetBridge in Settings.").foregroundStyle(.secondary)
                    }
                    ForEach(m.found) { pc in
                        Button { m.connect(pc) } label: {
                            HStack { Image(systemName: "desktopcomputer"); Text(pc.name); Spacer(); Text(pc.host).font(.caption).foregroundStyle(.secondary) }
                        }
                    }
                }
                Section("Connect by IP") {
                    TextField("192.168.1.20", text: $ip).keyboardType(.numbersAndPunctuation).autocorrectionDisabled()
                    Button("Connect") { m.connectByIp(ip) }.disabled(ip.isEmpty)
                }
                if let e = m.error { Text(e).foregroundStyle(.red) }
            }
            .navigationTitle("PCs")
            .refreshable { m.startDiscovery() }
        }
    }
}

struct SettingsTab: View {
    @EnvironmentObject var m: Model
    var body: some View {
        NavigationStack {
            Form {
                Section("Sound on the PC") {
                    VStack(alignment: .leading) {
                        Text("Volume \(Int((m.volume * 100).rounded()))%")
                        Slider(value: $m.volume, in: 0...4, step: 0.05)
                    }
                    Toggle("Mute", isOn: $m.muted)
                }
                Section {
                    Picker("Connection", selection: $m.mode) {
                        Text("Low delay").tag(0)
                        Text("Balanced").tag(1)
                        Text("Most stable").tag(2)
                    }
                    Toggle("Auto-reconnect", isOn: $m.autoReconnect)
                } header: { Text("Connection") } footer: {
                    Text("Low delay suits videos and games on strong Wi-Fi. Most stable adds a little delay but rides out weak Wi-Fi. Applies the next time you start the broadcast.")
                }
                Section {
                    Toggle("PC sound on iPhone", isOn: Binding(get: { m.pcSound }, set: { m.setPcSound($0) }))
                        .disabled(!m.connected)
                } footer: { Text("Plays your PC's sound through the iPhone, also with the app in the background.") }
                Section {
                    Button("Open iPhone Settings for HeadsetBridge") {
                        if let u = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(u) }
                    }
                } header: { Text("Permissions") } footer: {
                    Text("Local Network must be on, or the app can't find or reach your PC.")
                }
                Section("Updates") {
                    Text("New versions arrive through TestFlight automatically.")
                    Link("Open TestFlight", destination: URL(string: "itms-beta://")!)
                }
                Section("Tips") {
                    Text("To hear the sound only in your headset, turn the iPhone's volume all the way down while broadcasting.")
                    Text("Keep HeadsetBridge running on the PC, and the iPhone and PC on the same Wi-Fi or hotspot.")
                }
                Section("About") {
                    LabeledContent("Version", value: Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "?")
                }
            }
            .navigationTitle("Settings")
        }
    }
}
