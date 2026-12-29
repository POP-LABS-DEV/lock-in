// lockin-macos-auth — camera permission and LocalAuthentication prompt.
// Prints one label or yes/no. Never reports success without a real OS answer.

import AVFoundation
import Foundation
import LocalAuthentication

let args = CommandLine.arguments
guard args.count > 1 else {
    fputs("usage: lockin-macos-auth camera|request-camera|biometric\n", stderr)
    exit(2)
}

func cameraPresent() -> Bool {
    if #available(macOS 14.0, *) {
        return !AVCaptureDevice.DiscoverySession(
            deviceTypes: [.builtInWideAngleCamera, .external],
            mediaType: .video,
            position: .unspecified
        ).devices.isEmpty
    }
    return AVCaptureDevice.default(for: .video) != nil
}

func cameraLabel() -> String {
    if !cameraPresent() {
        return "missing"
    }
    switch AVCaptureDevice.authorizationStatus(for: .video) {
    case .authorized:
        return "ready"
    case .notDetermined:
        return "denied"
    case .denied, .restricted:
        return "denied"
    @unknown default:
        return "denied"
    }
}

switch args[1] {
case "camera":
    print(cameraLabel())
case "request-camera":
    if !cameraPresent() {
        print("missing")
        break
    }
    let sem = DispatchSemaphore(value: 0)
    AVCaptureDevice.requestAccess(for: .video) { _ in
        sem.signal()
    }
    sem.wait()
    print(cameraLabel())
case "biometric":
    let ctx = LAContext()
    var err: NSError?
    guard ctx.canEvaluatePolicy(.deviceOwnerAuthentication, error: &err) else {
        print("no")
        break
    }
    let sem = DispatchSemaphore(value: 0)
    var ok = false
    ctx.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: "Unlock Lock-In") { success, _ in
        ok = success
        sem.signal()
    }
    sem.wait()
    print(ok ? "yes" : "no")
default:
    fputs("unknown command\n", stderr)
    exit(2)
}
