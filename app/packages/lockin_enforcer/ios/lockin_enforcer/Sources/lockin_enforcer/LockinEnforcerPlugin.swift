import Flutter
import UIKit
import UserNotifications

public class LockinEnforcerPlugin: NSObject, FlutterPlugin {
  public static func register(with registrar: FlutterPluginRegistrar) {
    let messenger = registrar.messenger()
    EnforcerApiSetup.setUp(binaryMessenger: messenger, api: EnforcerHost())
    DeviceApiSetup.setUp(binaryMessenger: messenger, api: DeviceHostIos())
    _ = try? DeviceSigningKeyIos.seed()
    SafariProjection.publishFromStore()
    ScreenTimeEnforcer.shared.applyFromStore()
    AlarmSchedulerIos.sync(deferRing: true)
    BackgroundSyncIos.register()
    ContextHostIos.shared.start()
    DrivingHostIos.shared.refresh()
    UNUserNotificationCenter.current().getNotificationSettings { settings in
      DeviceHostIos.notificationsGranted =
        settings.authorizationStatus == .authorized
        || settings.authorizationStatus == .provisional
    }
  }
}
