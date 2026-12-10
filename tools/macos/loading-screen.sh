#!/bin/sh
# Native preparation window. The child retains prepared pipelines for launch.
set -eu
cd "$(dirname "$0")/../.."
root=$PWD
app="$root/target/native-tools/MacBox Loading.app"
bin="$app/Contents/MacOS/MacBoxLoading"
if [ ! -x "$bin" ] || [ "$root/tools/macos/loading-screen.sh" -nt "$bin" ]; then
    mkdir -p "$app/Contents/MacOS" "$root/target/swift-module-cache"
    cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>MacBoxLoading</string>
<key>CFBundleIdentifier</key><string>org.macbox.loading</string>
<key>CFBundleName</key><string>MacBox laden</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
    cat > "$root/target/native-tools/loading-screen.swift" <<'SWIFT'
import AppKit
import Darwin

struct PreparationProgress {
    var done = 0
    var total = 0
    var finished = false
    mutating func consume(_ line: String) {
        if line.hasPrefix("pipeline warmup: ") {
            let value = String(line.dropFirst("pipeline warmup: ".count))
            if let first = value.split(separator: " ").first {
                let pair = first.split(separator: "/")
                if pair.count == 2, let d = Int(pair[0]), let t = Int(pair[1]), t > 0 {
                    done = min(d, t); total = t
                } else if let t = Int(first), value.contains("known pipelines") {
                    total = t; done = 0
                }
            }
        }
        if line.hasPrefix("Preparation complete:") { finished = true; done = total }
    }
}

if CommandLine.arguments.contains("--self-test") {
    var p = PreparationProgress()
    p.consume("pipeline warmup: 200 known pipelines (0 entries ignored)")
    precondition(p.total == 200 && p.done == 0 && !p.finished)
    p.consume("pipeline warmup: 100/200 completed, 0 unavailable")
    precondition(p.done == 100 && !p.finished)
    p.consume("pipeline warmup: 200/200 completed, 0 unavailable")
    precondition(!p.finished, "Cache writes must finish before the window reports ready")
    p.consume("Preparation complete: 200 known pipelines. Persistent cache writes finished.")
    precondition(p.finished)
    print("Preparation progress tests passed")
    exit(0)
}

final class LoadingWindow: NSObject, NSApplicationDelegate, NSWindowDelegate {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 530, height: 245), styleMask: [.titled, .closable], backing: .buffered, defer: false)
    let status = NSTextField(labelWithString: "Voorbereiding starten…")
    let detail = NSTextField(wrappingLabelWithString: "Het spel start zodra de bekende shaders en pipelines klaar zijn.")
    let counter = NSTextField(labelWithString: "")
    let bar = NSProgressIndicator()
    let child = Process()
    var progress = PreparationProgress()
    var fragment = ""
    var tail: [String] = []
    var logfile: FileHandle?
    var logURL: URL?
    let pipe = Pipe()
    var lockFD: Int32 = -1

    func applicationDidFinishLaunching(_ notification: Notification) {
        window.title = "MacBox voorbereiden"
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.center()
        let title = NSTextField(labelWithString: "Even voorbereiden")
        title.font = .systemFont(ofSize: 24, weight: .semibold)
        status.font = .systemFont(ofSize: 15, weight: .medium)
        detail.textColor = .secondaryLabelColor
        counter.font = .monospacedDigitSystemFont(ofSize: 13, weight: .regular)
        bar.style = .bar
        bar.isIndeterminate = true
        bar.startAnimation(nil)
        let stack = NSStackView(views: [title, status, bar, counter, detail])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 14
        stack.translatesAutoresizingMaskIntoConstraints = false
        window.contentView!.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: window.contentView!.leadingAnchor, constant: 28),
            stack.trailingAnchor.constraint(equalTo: window.contentView!.trailingAnchor, constant: -28),
            stack.topAnchor.constraint(equalTo: window.contentView!.topAnchor, constant: 25),
            bar.widthAnchor.constraint(equalTo: stack.widthAnchor),
            detail.widthAnchor.constraint(equalTo: stack.widthAnchor)
        ])
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        do { try start() } catch { failure(error.localizedDescription) }
    }

    func start() throws {
        let args = Array(CommandLine.arguments.dropFirst())
        guard args.count >= 2 else { throw NSError(domain: "MacBox", code: 1, userInfo: [NSLocalizedDescriptionKey: "Geen startopdracht opgegeven."]) }
        let env = ProcessInfo.processInfo.environment
        let logdir = env["MACBOX_LOADING_LOG_DIR"].map { URL(fileURLWithPath: $0) }
            ?? FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("macbox-gdk/logs")
        try FileManager.default.createDirectory(at: logdir, withIntermediateDirectories: true)
        if env["MACBOX_LOADING_RUNNER"] == nil {
            // Avoid two launchers competing for the GPU or the same title data.
            let lockpath = logdir.appendingPathComponent("launcher.lock").path
            lockFD = Darwin.open(lockpath, O_CREAT | O_RDWR, mode_t(0o600))
            guard lockFD >= 0 && flock(lockFD, LOCK_EX | LOCK_NB) == 0 else {
                throw NSError(domain: "MacBox", code: 2, userInfo: [NSLocalizedDescriptionKey: "MacBox wordt al gestart of is nog actief. Sluit het bestaande spelvenster eerst."])
            }
            // Also detect a game launched with the older terminal-only script.
            let ps = Process(), psout = Pipe()
            ps.executableURL = URL(fileURLWithPath: "/bin/ps")
            ps.arguments = ["-axo", "comm="]
            ps.standardOutput = psout
            try ps.run()
            let running = String(decoding: psout.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
            ps.waitUntilExit()
            let root = URL(fileURLWithPath: args[0]).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().path
            if running.split(separator: "\n").contains(where: { $0.hasPrefix(root + "/target/") && $0.hasSuffix("/gdk-run.exe") }) {
                throw NSError(domain: "MacBox", code: 2, userInfo: [NSLocalizedDescriptionKey: "Er draait al een MacBox-sessie. Sluit het bestaande spelvenster voordat je opnieuw start."])
            }
        }
        logURL = logdir.appendingPathComponent("start-\(Int(Date().timeIntervalSince1970)).log")
        FileManager.default.createFile(atPath: logURL!.path, contents: nil)
        logfile = try FileHandle(forWritingTo: logURL!)
        child.executableURL = URL(fileURLWithPath: env["MACBOX_LOADING_RUNNER"] ?? args[0])
        child.arguments = Array(args.dropFirst())
        child.standardOutput = pipe
        child.standardError = pipe
        var childEnvironment = env
        if childEnvironment["RUST_LOG"] == nil {
            childEnvironment["RUST_LOG"] = "warn,gdk_gpu::metal=info,gdk_gpu::queue=info"
        }
        child.environment = childEnvironment
        pipe.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            if data.isEmpty { handle.readabilityHandler = nil; return }
            DispatchQueue.main.async {
                guard let self = self else { return }
                self.logfile?.write(data)
                self.receive(String(decoding: data, as: UTF8.self))
            }
        }
        child.terminationHandler = { [weak self] process in
            DispatchQueue.main.async {
                guard let self = self else { return }
                if process.terminationStatus == 0 { NSApp.terminate(nil) }
                else { self.failure(self.tail.suffix(4).joined(separator: "\n")) }
            }
        }
        try child.run()
    }

    func receive(_ text: String) {
        fragment += text
        let lines = fragment.components(separatedBy: "\n")
        fragment = lines.last ?? ""
        for line in lines.dropLast() {
            if !line.isEmpty { tail.append(line); if tail.count > 12 { tail.removeFirst() } }
            progress.consume(line)
            if progress.finished && (line.contains("metal: presenting through the window") || line.contains("frame presented")) {
                window.orderOut(nil)
                NSApp.setActivationPolicy(.accessory)
            }
            if line.hasPrefix("Preparing shaders") { status.stringValue = "Shaders en pipelines voorbereiden…" }
        }
        if progress.total > 0 {
            bar.stopAnimation(nil); bar.isIndeterminate = false
            bar.maxValue = Double(progress.total); bar.doubleValue = Double(progress.done)
            counter.stringValue = "\(progress.done) van \(progress.total) pipelines · \(100 * progress.done / progress.total)%"
            status.stringValue = progress.done == progress.total ? "Cache opslaan…" : "Shaders en pipelines voorbereiden…"
        }
        if progress.finished {
            // The preparation marker is emitted only after archive writes finish.
            // Keep the child alive so --launch reuses its prepared objects.
            if child.arguments?.contains("--launch") == true && window.isVisible {
                status.stringValue = "Spel starten…"
                detail.stringValue = "Voorbereiding afgerond. Wachten op het eerste beeld van het spel."
            } else if child.arguments?.contains("--launch") != true {
                status.stringValue = "Voorbereiding afgerond"
            }
        }
    }

    func failure(_ message: String) {
        bar.stopAnimation(nil); bar.isIndeterminate = false
        status.stringValue = "Starten is niet gelukt"
        detail.stringValue = "\(String(message.suffix(220)))\nLog: \(logURL?.path ?? "niet beschikbaar")"
        window.makeKeyAndOrderFront(nil)
        NSApp.setActivationPolicy(.regular)
        NSApp.activate(ignoringOtherApps: true)
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        if child.isRunning && !progress.finished {
            let alert = NSAlert()
            alert.messageText = "Voorbereiding stoppen?"
            alert.informativeText = "Het spel wordt dan niet gestart."
            alert.addButton(withTitle: "Doorgaan met laden")
            alert.addButton(withTitle: "Stoppen")
            if alert.runModal() == .alertFirstButtonReturn { return false }
            child.terminate()
        }
        if child.isRunning && progress.finished {
            window.orderOut(nil)
            NSApp.setActivationPolicy(.accessory)
            return false
        }
        NSApp.terminate(nil)
        return true
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let delegate = LoadingWindow()
app.delegate = delegate
app.run()
SWIFT
    /usr/bin/swiftc -swift-version 5 -O -module-cache-path "$root/target/swift-module-cache" "$root/target/native-tools/loading-screen.swift" -o "$bin"
fi
exec "$bin" "$root/tools/macos/run.sh" "$@"
