import BackgroundTasks
import Flutter
import Security
import UIKit
import lockin_enforcer

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate {
  private var secretsChannel: FlutterMethodChannel?

  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    BackgroundSyncIos.register()
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }

  func didInitializeImplicitFlutterEngine(_ engineBridge: FlutterImplicitEngineBridge) {
    GeneratedPluginRegistrant.register(with: engineBridge.pluginRegistry)
    let channel = FlutterMethodChannel(
      name: "chrisalexanderpop.lockin.app/secrets",
      binaryMessenger: engineBridge.applicationRegistrar.messenger()
    )
    secretsChannel = channel
    channel.setMethodCallHandler { call, result in
      switch call.method {
      case "storeAccountKey":
        guard let typed = call.arguments as? FlutterStandardTypedData, typed.data.count == 32 else {
          result(FlutterError(code: "BAD_ARGS", message: "32-byte account key required", details: nil))
          return
        }
        if AccountKeychain.store(typed.data) {
          result(nil)
        } else {
          result(FlutterError(code: "SECRETS", message: "keychain store failed", details: nil))
        }
      case "loadAccountKey":
        if let data = AccountKeychain.load(), data.count == 32 {
          result(FlutterStandardTypedData(bytes: data))
        } else {
          result(nil)
        }
      default:
        result(FlutterMethodNotImplemented)
      }
    }
  }

  override func applicationDidEnterBackground(_ application: UIApplication) {
    BackgroundSyncIos.schedule()
    super.applicationDidEnterBackground(application)
  }
}

private enum AccountKeychain {
  static let service = "chrisalexanderpop.lockin.app"
  static let account = "account.key"

  static func load() -> Data? {
    var query = baseQuery()
    query[kSecReturnData as String] = true
    query[kSecMatchLimit as String] = kSecMatchLimitOne
    var item: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &item)
    guard status == errSecSuccess else { return nil }
    return item as? Data
  }

  static func store(_ data: Data) -> Bool {
    SecItemDelete(baseQuery() as CFDictionary)
    var query = baseQuery()
    query[kSecValueData as String] = data
    query[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
    return SecItemAdd(query as CFDictionary, nil) == errSecSuccess
  }

  private static func baseQuery() -> [String: Any] {
    [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: service,
      kSecAttrAccount as String: account,
    ]
  }
}
