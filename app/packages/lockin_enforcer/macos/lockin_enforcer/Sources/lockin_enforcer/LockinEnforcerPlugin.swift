import Cocoa
import FlutterMacOS

/// Registers the macOS plugin. Enforcement stays in the Dart UDS client that
/// talks to `lockind-macos`. The method channel is unused on Mac.
public class LockinEnforcerPlugin: NSObject, FlutterPlugin {
  public static func register(with registrar: FlutterPluginRegistrar) {
    let channel = FlutterMethodChannel(
      name: "dev.lockin.enforcer",
      binaryMessenger: registrar.messenger
    )
    let instance = LockinEnforcerPlugin()
    registrar.addMethodCallDelegate(instance, channel: channel)
  }

  public func handle(_ call: FlutterMethodCall, result: @escaping FlutterResult) {
    result(
      FlutterError(
        code: "unimplemented",
        message: "Mac enforcement uses the lockind-macos socket, not this method channel.",
        details: call.method
      )
    )
  }
}
