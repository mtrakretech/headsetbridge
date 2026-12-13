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
            .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in
                // Back in the app while streaming: make sure the iPhone speaker is still down.
                if model.live && model.headsetOnly { SystemVolume.silence() }
            }
            .onReceive(NotificationCenter.default.publisher(for: UIApplication.willEnterForegroundNotification)) { _ in
                model.startDiscovery()
                if !model.connected { model.reconnect() }
            }
        }
    }
}

/// Apple's "Start Broadcast" button, preset to our extension (only shows our app's sound
/// option). Its own image is removed and the button stretched over the whole circle: the
/// headset icon is drawn by SwiftUI underneath, so it sits exactly in the middle and the
/// whole circle is tappable.
struct BroadcastButton: UIViewRepresentable {
    func makeUIView(context: Context) -> RPSystemBroadcastPickerView {
        let v = RPSystemBroadcastPickerView(frame: CGRect(x: 0, y: 0, width: 150, height: 150))
        v.preferredExtension = Shared.broadcastId
        v.showsMicrophoneButton = false
        v.backgroundColor = .clear
        fit(v)
        return v
    }
    func updateUIView(_ v: RPSystemBroadcastPickerView, context: Context) { fit(v) }

    private func fit(_ v: RPSystemBroadcastPickerView) {
        for b in v.subviews.compactMap({ $0 as? UIButton }) {
            b.setImage(UIImage(), for: .normal)
            b.setImage(UIImage(), for: .highlighted)
            b.frame = v.bounds
            b.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        }
    }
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
                    .shadow(color: (m.live ? Color.green : Color.accentColor).opacity(0.4), radius: 14)
                Image(systemName: "headphones")
                    .font(.system(size: 64, weight: .semibold))
                    .foregroundStyle(.white)
                    .allowsHitTesting(false)
                BroadcastButton().frame(width: 150, height: 150).clipShape(Circle())
            }
            .frame(width: 150, height: 150)
            Text(title).font(.title2.bold()).multilineTextAlignment(.center)
            Text(subtitle).font(.subheadline).foregroundStyle(.secondary).multilineTextAlignment(.center).padding(.horizontal)
            if m.pcName != nil && !m.live {
                Label(m.statusText, systemImage: m.connected ? "checkmark.circle.fill" : "exclamationmark.circle")
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(m.connected ? .green : .orange)
            }
            if case .awaitingApproval(let code) = m.state {
                Text("Code on your PC: \(code)").font(.title3.monospaced().bold())
            }
            HStack {
                if m.connected { Chip(text: "Wi-Fi") }
                if m.rtt > 0 { Chip(text: String(format: "%.0f ms", m.rtt)) }
                if m.muted { Chip(text: "Muted on PC") }
                if m.pcSound { Chip(text: "PC sound on iPhone") }
                if m.live && m.headsetOnly { Chip(text: "Headset only") }
            }
            if m.live && m.headsetOnly && m.speakerVolume > 0.01 {
                Label("Still hear the iPhone? Press its volume-down button all the way. The headset keeps full sound.", systemImage: "speaker.slash")
                    .font(.footnote).foregroundStyle(.orange).padding(.horizontal)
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
    @State private var showHidden = false
    @State private var renaming: FoundPc?
    @State private var renameText = ""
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
                        if !m.connected { Button("Try again") { m.reconnect(force: true) } }
                        else { Button("Disconnect") { m.disconnect() } }
                        Button("Forget this PC", role: .destructive) { m.forget() }
                    }
                }
                Section {
                    if m.found.isEmpty {
                        Text("Looking… HeadsetBridge must be running on your PC, on the same Wi-Fi. If nothing appears, allow Local Network for HeadsetBridge in Settings.").foregroundStyle(.secondary)
                    }
                    let hiddenPcs = m.found.filter { m.hidden.contains($0.key) && !m.isChosen($0) }
                    ForEach(m.found.filter { showHidden || !hiddenPcs.contains($0) }) { pc in
                        let isHidden = hiddenPcs.contains(pc)
                        Button { m.connect(pc) } label: {
                            HStack {
                                Image(systemName: "desktopcomputer")
                                VStack(alignment: .leading) {
                                    Text(m.displayName(pc))
                                    if m.displayName(pc) != pc.name { Text(pc.name).font(.caption).foregroundStyle(.secondary) }
                                }
                                Spacer()
                                Text(isHidden ? "Hidden" : pc.host).font(.caption).foregroundStyle(.secondary)
                            }
                            .opacity(isHidden ? 0.6 : 1)
                        }
                        .contextMenu {
                            Button("Rename") { renameText = m.displayName(pc); renaming = pc }
                            if !m.isChosen(pc) {
                                Button(isHidden ? "Show in list" : "Hide from list") { m.setHidden(pc, !isHidden) }
                            }
                        }
                        .swipeActions {
                            if !m.isChosen(pc) {
                                Button(isHidden ? "Show" : "Hide") { m.setHidden(pc, !isHidden) }.tint(.gray)
                            }
                            Button("Rename") { renameText = m.displayName(pc); renaming = pc }.tint(.blue)
                        }
                    }
                    if !hiddenPcs.isEmpty {
                        Button(showHidden ? "Hide hidden PCs" : "Show \(hiddenPcs.count) hidden PC\(hiddenPcs.count > 1 ? "s" : "")") { showHidden.toggle() }
                            .foregroundStyle(.secondary)
                    }
                } header: {
                    Text("PCs on this Wi-Fi")
                } footer: {
                    Text("Swipe a PC or touch and hold it to rename it on this iPhone or hide it from the list.")
                }
                Section("Connect by IP") {
                    TextField("192.168.1.20", text: $ip).keyboardType(.numbersAndPunctuation).autocorrectionDisabled()
                    Button("Connect") { m.connectByIp(ip) }.disabled(ip.isEmpty)
                }
                if let e = m.error { Text(e).foregroundStyle(.red) }
            }
            .navigationTitle("PCs")
            .refreshable { m.startDiscovery() }
            .alert("Rename PC", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
                TextField(renaming?.name ?? "Name", text: $renameText)
                Button("Save") { if let pc = renaming { m.rename(pc, to: renameText) }; renaming = nil }
                Button("Cancel", role: .cancel) { renaming = nil }
            } message: {
                Text("Only changes the name on this iPhone. Leave empty to use the PC's own name.")
            }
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
                    Toggle("Sound only in the headset", isOn: $m.headsetOnly)
                } footer: {
                    Text("While streaming, the iPhone's own speaker is turned down so you hear the sound only in the headset. Your volume comes back when you stop.")
                }
                Section {
                    Toggle("Pause the PC while the iPhone plays", isOn: $m.pausePc)
                } footer: {
                    Text("Music or videos on the PC pause while your iPhone's sound plays in the headset, and resume after.")
                }
                Section {
                    Picker("Stream mode", selection: $m.mode) {
                        Text("Low delay").tag(0)
                        Text("Balanced").tag(1)
                        Text("Stable").tag(2)
                    }
                    .pickerStyle(.segmented)
                } header: { Text("Stream mode") } footer: {
                    Text("Low delay for videos and games on good Wi-Fi. Stable if the sound cuts out. Applies the next time you start a broadcast.")
                }
                Section {
                    Toggle("Reconnect automatically", isOn: $m.autoReconnect)
                    if let host = Shared.host { LabeledContent("PC address", value: "\(host):\(Shared.port)") }
                    if m.rtt > 0 { LabeledContent("Delay", value: String(format: "%.0f ms", m.rtt)) }
                } header: { Text("Connection") }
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
                Section("About") {
                    LabeledContent("Version", value: Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "?")
                }
            }
            .navigationTitle("Settings")
        }
    }
}
