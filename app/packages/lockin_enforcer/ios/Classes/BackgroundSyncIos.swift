import BackgroundTasks
import Foundation

/// Best-effort background refresh. iOS decides when the task runs. The handler
/// reapplies Screen Time shields, Safari hosts, due rearms, and alarm clocks.
///
/// `BGTaskScheduler.register` aborts the process if the same identifier is
/// registered twice. AppDelegate registers before launch finishes, and the
/// Flutter plugin also calls `register()`, so this entry point is idempotent.
public enum BackgroundSyncIos {
  public static let taskId = "chrisalexanderpop.lockin.app.refresh"
  private static let registerLock = NSLock()
  private static var registered = false

  /// True after the first successful `register()` in this process.
  public static var isRegistered: Bool {
    registerLock.lock()
    defer { registerLock.unlock() }
    return registered
  }

  public static func register() {
    registerLock.lock()
    let already = registered
    if !already { registered = true }
    registerLock.unlock()
    if already {
      schedule()
      return
    }
    BGTaskScheduler.shared.register(forTaskWithIdentifier: taskId, using: nil) { task in
      handle(task as? BGAppRefreshTask)
    }
    schedule()
  }

  public static func schedule() {
    let request = BGAppRefreshTaskRequest(identifier: taskId)
    request.earliestBeginDate = Date(timeIntervalSinceNow: 15 * 60)
    try? BGTaskScheduler.shared.submit(request)
  }

  static func handle(_ task: BGAppRefreshTask?) {
    schedule()
    task?.expirationHandler = {}
    refreshNow()
    task?.setTaskCompleted(success: true)
  }

  static func refreshNow() {
    if let dir = try? PolicyFiles.directory() {
      _ = try? UniFfi.applyDueRearms(
        filesDir: dir, nowUnixMs: Int64(Date().timeIntervalSince1970 * 1000))
    }
    ScreenTimeEnforcer.shared.applyFromStore()
    SafariProjection.publishFromStore()
    AlarmSchedulerIos.sync(deferRing: true)
    try? NetworkSessionIos.ensure()
  }
}
