// lockin-macos-host — AppKit run loop for NSWorkspace events, NSPanel overlay,
// ScreenCaptureKit frames, Accessibility titles, and Core Location.
// Talks to lockind-macos over a bidirectional host.sock.
// Event source is NSWorkspace notifications, not a polling loop.

import AppKit
import ApplicationServices
import CoreLocation
import Foundation
import ScreenCaptureKit

final class HostApp: NSObject, NSApplicationDelegate, CLLocationManagerDelegate {
    var panel: NSPanel?
    var sockFd: Int32 = -1
    let stateDir: String
    var readSource: DispatchSourceRead?
    var leftover = Data()
    let locationManager = CLLocationManager()
    var lastFix: CLLocation?

    init(stateDir: String) {
        self.stateDir = stateDir
        super.init()
        locationManager.delegate = self
        locationManager.desiredAccuracy = kCLLocationAccuracyHundredMeters
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSWorkspace.shared.notificationCenter.addObserver(
            self,
            selector: #selector(activated(_:)),
            name: NSWorkspace.didActivateApplicationNotification,
            object: nil
        )
        connect()
        if let app = NSWorkspace.shared.frontmostApplication {
            sendActivate(app)
        }
        locationManager.requestWhenInUseAuthorization()
        locationManager.startUpdatingLocation()
    }

    @objc func activated(_ note: Notification) {
        guard let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication else {
            return
        }
        sendActivate(app)
    }

    func sanitizeField(_ value: String) -> String {
        value
            .replacingOccurrences(of: "\r", with: " ")
            .replacingOccurrences(of: "\n", with: " ")
            .replacingOccurrences(of: "\t", with: " ")
    }

    func sendActivate(_ app: NSRunningApplication) {
        let bundle = sanitizeField(app.bundleIdentifier ?? app.localizedName ?? "")
        var title = windowTitle(pid: app.processIdentifier) ?? app.localizedName ?? ""
        title = sanitizeField(title)
        sendLine("activate\t\(app.processIdentifier)\t\(bundle)\t\(title)")
    }

    func windowTitle(pid: pid_t) -> String? {
        guard AXIsProcessTrusted() else { return nil }
        let app = AXUIElementCreateApplication(pid)
        var focused: AnyObject?
        let err = AXUIElementCopyAttributeValue(app, kAXFocusedWindowAttribute as CFString, &focused)
        guard err == .success, let window = focused else { return nil }
        guard CFGetTypeID(window) == AXUIElementGetTypeID() else { return nil }
        var title: AnyObject?
        let terr = AXUIElementCopyAttributeValue(window as! AXUIElement, kAXTitleAttribute as CFString, &title)
        guard terr == .success else { return nil }
        return title as? String
    }

    func connect() {
        let path = (stateDir as NSString).appendingPathComponent("host.sock")
        sockFd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard sockFd >= 0 else { return }
        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        path.withCString { src in
            withUnsafeMutablePointer(to: &addr.sun_path) { dest in
                dest.withMemoryRebound(to: CChar.self, capacity: 104) { ptr in
                    strncpy(ptr, src, 103)
                }
            }
        }
        let len = socklen_t(MemoryLayout<sockaddr_un>.size)
        let rc = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sap in
                Darwin.connect(sockFd, sap, len)
            }
        }
        if rc != 0 {
            close(sockFd)
            sockFd = -1
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in
                self?.connect()
            }
            return
        }
        let fd = sockFd
        let source = DispatchSource.makeReadSource(fileDescriptor: fd, queue: .main)
        source.setEventHandler { [weak self] in
            self?.readCommands()
        }
        source.setCancelHandler {
            if fd >= 0 {
                close(fd)
            }
        }
        source.resume()
        readSource = source
    }

    func sendLine(_ line: String) {
        guard sockFd >= 0 else { return }
        var payload = line
        if !payload.hasSuffix("\n") { payload.append("\n") }
        payload.withCString { ptr in
            _ = Darwin.write(sockFd, ptr, strlen(ptr))
        }
    }

    func readCommands() {
        var buf = [UInt8](repeating: 0, count: 65536)
        let n = Darwin.read(sockFd, &buf, buf.count)
        if n <= 0 {
            readSource?.cancel()
            sockFd = -1
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in
                self?.connect()
            }
            return
        }
        leftover.append(contentsOf: buf[0..<n])
        if leftover.count > 65_536 {
            leftover.removeAll(keepingCapacity: false)
            readSource?.cancel()
            sockFd = -1
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in
                self?.connect()
            }
            return
        }
        while let range = leftover.firstRange(of: Data([0x0a])) {
            let lineData = leftover.subdata(in: leftover.startIndex..<range.lowerBound)
            leftover.removeSubrange(leftover.startIndex...range.lowerBound)
            if let line = String(data: lineData, encoding: .utf8) {
                handleCommand(line)
            }
        }
    }

    func handleCommand(_ line: String) {
        let parts = line.split(separator: "\t", omittingEmptySubsequences: false).map(String.init)
        guard let kind = parts.first else { return }
        if kind == "overlay hide" || line == "overlay hide" {
            hideOverlay()
            return
        }
        if kind.hasPrefix("overlay show") || (parts.count >= 1 && parts[0] == "overlay show") {
            let app = parts.count > 1 ? parts[1] : ""
            let headline = parts.count > 2 ? parts[2] : "Blocked by Lock-In"
            let detail = parts.count > 3 ? parts[3] : ""
            let rule = parts.count > 4 ? parts[4] : ""
            let ends = parts.count > 5 ? parts[5] : ""
            showOverlay(app: app, headline: headline, detail: detail, rule: rule, ends: ends)
            return
        }
        if parts[0] == "hide", parts.count > 1 {
            hideApp(parts[1])
            return
        }
        if parts[0] == "quit", parts.count > 1 {
            quitApp(parts[1])
            return
        }
        if parts[0] == "capture" {
            let app = parts.count > 1 ? parts[1] : ""
            captureFrame(app: app)
            return
        }
        if parts[0] == "location" {
            sendLocation()
        }
    }

    func hideApp(_ bundle: String) {
        for app in NSWorkspace.shared.runningApplications where app.bundleIdentifier == bundle {
            app.hide()
        }
    }

    func quitApp(_ bundle: String) {
        for app in NSWorkspace.shared.runningApplications where app.bundleIdentifier == bundle {
            app.terminate()
        }
    }

    func showOverlay(app: String, headline: String, detail: String, rule: String, ends: String) {
        if panel == nil {
            let frame = NSScreen.main?.frame ?? NSRect(x: 0, y: 0, width: 800, height: 600)
            let p = NSPanel(
                contentRect: frame,
                styleMask: [.borderless, .nonactivatingPanel],
                backing: .buffered,
                defer: false
            )
            p.level = .screenSaver
            p.isOpaque = true
            p.backgroundColor = NSColor.black.withAlphaComponent(0.92)
            p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
            panel = p
        }
        let text = NSTextField(wrappingLabelWithString: "\(headline)\n\(detail)\nRule: \(rule)\n\(ends)")
        text.textColor = .white
        text.alignment = .center
        text.font = NSFont.systemFont(ofSize: 22)
        text.drawsBackground = false
        panel?.contentView = text
        panel?.orderFrontRegardless()
        _ = app
    }

    func hideOverlay() {
        panel?.orderOut(nil)
    }

    func captureFrame(app: String) {
        if #available(macOS 14.0, *) {
            Task {
                await captureModern(app: app)
            }
        } else {
            sendLine("frame-error\tScreenCaptureKit requires macOS 14")
        }
    }

    @available(macOS 14.0, *)
    func captureModern(app: String) async {
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
            guard let display = content.displays.first else {
                sendLine("frame-error\tno display")
                return
            }
            let filter = SCContentFilter(display: display, excludingWindows: [])
            let config = SCStreamConfiguration()
            config.width = min(display.width, 1280)
            config.height = min(display.height, 800)
            config.showsCursor = false
            let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
            let rep = NSBitmapImageRep(cgImage: image)
            guard let jpeg = rep.representation(using: .jpeg, properties: [.compressionFactor: 0.6]) else {
                sendLine("frame-error\tjpeg")
                return
            }
            let b64 = jpeg.base64EncodedString()
            sendLine("frame\t\(app)\t\(image.width)\t\(image.height)\t\(b64)")
        } catch {
            sendLine("frame-error\t\(error.localizedDescription)")
        }
    }

    func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        lastFix = locations.last
        sendLocation()
    }

    func sendLocation() {
        guard let fix = lastFix else {
            sendLine("location\tnone")
            return
        }
        sendLine("location\t\(fix.coordinate.latitude)\t\(fix.coordinate.longitude)\t\(fix.horizontalAccuracy)")
    }
}

let args = CommandLine.arguments
let defaultState = NSHomeDirectory() + "/Library/Application Support/Lock-In-dev/state"
let state = args.count > 1 ? args[1] : defaultState
let app = NSApplication.shared
let delegate = HostApp(stateDir: state)
app.delegate = delegate
app.setActivationPolicy(.accessory)
app.run()
