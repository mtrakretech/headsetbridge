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
                model.sendClipboardIfNew()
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
    /// When this number goes up, the button is pressed for the user (auto-start).
    var tick = 0
    final class Coordinator { var last = 0 }
    func makeCoordinator() -> Coordinator { Coordinator() }
    func makeUIView(context: Context) -> RPSystemBroadcastPickerView {
        let v = RPSystemBroadcastPickerView(frame: CGRect(x: 0, y: 0, width: 150, height: 150))
        v.preferredExtension = Shared.broadcastId
        v.showsMicrophoneButton = false
        v.backgroundColor = .clear
        fit(v)
        return v
    }
    func updateUIView(_ v: RPSystemBroadcastPickerView, context: Context) {
        fit(v)
        if tick != context.coordinator.last {
            context.coordinator.last = tick
            if tick > 0 { v.subviews.compactMap { $0 as? UIButton }.first?.sendActions(for: .touchUpInside) }
        }
    }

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
    var style = 0
    @State private var bars = Array(repeating: CGFloat(0.05), count: 32)
    private let tick = Timer.publish(every: 0.06, on: .main, in: .common).autoconnect()
    var body: some View {
        if style == 0 { scrolling } else { animated }
    }

    /// The classic scrolling history of the level.
    private var scrolling: some View {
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

    /// Equalizer, ribbon, dots and orb, drawn from the current level and the clock.
    private var animated: some View {
        TimelineView(.animation) { tl in
            Canvas { ctx, size in
                let t = CGFloat(tl.date.timeIntervalSinceReferenceDate)
                let lvl = CGFloat(min(1, max(0, level * 1.6))).squareRoot()
                let live = lvl > 0.02
                let h = size.height, w = size.width, mid = h / 2
                let a = Color.accentColor
                let idle = Color.gray.opacity(0.35)
                func tint(_ f: CGFloat) -> Color { a.opacity(0.55 + 0.45 * f) }
                switch style {
                case 1: // Equalizer
                    let n = 24, gap: CGFloat = 4
                    let bw = (w - gap * CGFloat(n - 1)) / CGFloat(n)
                    for k in 0..<n {
                        let kf = CGFloat(k)
                        let tilt = 1 - 0.55 * kf / CGFloat(n)
                        let wave = 0.4 + 0.6 * (sin(kf * 0.9 + t * 5) * 0.5 + 0.5)
                        let bh = min(h, max(3, 3 + (h - 3) * lvl * wave * tilt))
                        let r = CGRect(x: kf * (bw + gap), y: h - bh, width: bw, height: bh)
                        ctx.fill(Path(roundedRect: r, cornerRadius: 2), with: .color(live ? tint(kf / CGFloat(n)) : idle))
                        if live { ctx.fill(Path(roundedRect: CGRect(x: r.minX, y: max(0, r.minY - 5), width: bw, height: 2), cornerRadius: 1), with: .color(a.opacity(0.8))) }
                    }
                case 2: // Ribbon
                    let amp = mid * max(lvl, 0.04)
                    for (i, p) in [(0.35, 1.3, 0.0), (0.6, 1.0, 1.7), (1.0, 0.8, 3.1)].enumerated() {
                        var path = Path()
                        let steps = max(8, Int(w / 3))
                        for s in 0...steps {
                            let u = CGFloat(s) / CGFloat(steps)
                            let env = sin(u * .pi)
                            let y = (sin(u * 9 + t * 3 * p.1 + p.2) * 0.6 + sin(u * 4 - t * 2 * p.1) * 0.4) * amp * env
                            if s == 0 { path.move(to: CGPoint(x: 0, y: mid + y)) } else { path.addLine(to: CGPoint(x: u * w, y: mid + y)) }
                        }
                        ctx.stroke(path, with: .color(live ? a.opacity(p.0) : idle), style: StrokeStyle(lineWidth: i == 2 ? 3 : 2, lineCap: .round))
                    }
                case 3: // Dots
                    let n = 24
                    let step = w / CGFloat(n)
                    for k in 0..<n {
                        let kf = CGFloat(k)
                        let wave = 0.5 + 0.5 * sin(kf * 0.45 - t * 4.5)
                        let r = max(2, 2 + (mid - 2) * lvl * wave)
                        let c = CGPoint(x: step * (kf + 0.5), y: mid)
                        ctx.fill(Path(ellipseIn: CGRect(x: c.x - r, y: c.y - r, width: r * 2, height: r * 2)), with: .color(live ? tint(kf / CGFloat(n)) : idle))
                    }
                default: // Orb
                    let c = CGPoint(x: w / 2, y: mid)
                    for k in 0..<3 {
                        let phase = (t * (0.4 + lvl * 0.9) + CGFloat(k) / 3).truncatingRemainder(dividingBy: 1)
                        let r = mid * (0.35 + 0.65 * phase) * (0.6 + 0.4 * lvl)
                        ctx.stroke(Path(ellipseIn: CGRect(x: c.x - r, y: c.y - r, width: r * 2, height: r * 2)), with: .color(a.opacity((1 - phase) * 0.8 * max(lvl, 0.15))), lineWidth: 2)
                    }
                    let core = mid * (0.28 + 0.2 * lvl * (0.7 + 0.3 * abs(sin(t * 9))))
                    ctx.fill(Path(ellipseIn: CGRect(x: c.x - core, y: c.y - core, width: core * 2, height: core * 2)), with: .color(a))
                }
            }
        }
        .frame(height: 60)
    }
}

struct StreamTab: View {
    @EnvironmentObject var m: Model
    var body: some View {
        VStack(spacing: 18) {
            Spacer()
            if m.live { SoundWave(level: m.level, style: m.wave) }
            ZStack {
                Circle().fill(m.live ? Color.green : Color.accentColor).frame(width: 150, height: 150)
                    .shadow(color: (m.live ? Color.green : Color.accentColor).opacity(0.4), radius: 14)
                Image(systemName: "headphones")
                    .font(.system(size: 64, weight: .semibold))
                    .foregroundStyle(.white)
                    .allowsHitTesting(false)
                BroadcastButton(tick: m.startTick).frame(width: 150, height: 150).clipShape(Circle())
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

/// A fake, moving level so every animation style can be judged in Settings.
struct SoundWavePreview: View {
    var style: Int
    var body: some View {
        TimelineView(.animation) { tl in
            let t = Float(tl.date.timeIntervalSinceReferenceDate)
            SoundWave(level: 0.45 + 0.4 * sin(t * 1.7), style: style)
        }
    }
}

struct SettingsTab: View {
    @EnvironmentObject var m: Model
    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Toggle("Clipboard sync", isOn: $m.clipSync)
                    if m.clipSync, let last = m.lastClipShown {
                        Text("Last: \(last)").font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                } header: { Text("Clipboard") } footer: {
                    Text("Text and pictures copied on the PC land on this iPhone's clipboard, and what you copy here goes to the PC when you open HeadsetBridge. iOS allows this only while the app is open.")
                }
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
                    Picker("Style", selection: $m.wave) {
                        Text("Bars").tag(0)
                        Text("Equalizer").tag(1)
                        Text("Ribbon").tag(2)
                        Text("Dots").tag(3)
                        Text("Orb").tag(4)
                    }
                    SoundWavePreview(style: m.wave)
                } header: { Text("Sound animation") }
                Section {
                    Toggle("Connect automatically", isOn: $m.autoReconnect)
                    Toggle("Start broadcast when the app opens", isOn: $m.autoStart)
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
                Section("Developer") {
                    HStack(spacing: 16) {
                        Image("Developer").resizable().scaledToFill()
                            .frame(width: 64, height: 64).clipShape(Circle())
                            .overlay(Circle().stroke(Color.accentColor, lineWidth: 2))
                        VStack(alignment: .leading, spacing: 2) {
                            Text("MTR").font(.title3.bold())
                            Text("Developer of HeadsetBridge").font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    .padding(.vertical, 4)
                    Link(destination: URL(string: "https://wa.me/9647502156167")!) {
                        Label("WhatsApp", systemImage: "message.fill").foregroundStyle(Color(red: 0.15, green: 0.83, blue: 0.4))
                    }
                    Link(destination: URL(string: "https://github.com/mtrakretech/headsetbridge")!) {
                        Label("GitHub", systemImage: "chevron.left.forwardslash.chevron.right")
                    }
                    LabeledContent("Version", value: Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "?")
                }
            }
            .navigationTitle("Settings")
        }
    }
}
