import Foundation
import UserNotifications

/// Schedules local notifications for saved alarm plans. iOS cannot keep an
/// Android-style foreground alarm service; a notification is what the OS allows
/// while Lock-In is not in front.
enum AlarmSchedulerIos {
  static func sync(deferRing: Bool) {
    guard let dir = try? PolicyFiles.directory() else { return }
    let now = Int64(Date().timeIntervalSince1970 * 1000)
    let offset = Int32(TimeZone.current.secondsFromGMT() / 60)
    let usage = UsageStoreIos.evalContextUsage()
    guard
      let encoded = try? UniFfi.syncAlarms(
        filesDir: dir,
        nowUnixMs: now,
        utcOffsetMinutes: offset,
        foregroundPackage: "",
        usageCounters: usage,
        deferRing: deferRing)
    else {
      scheduleFromPlansFile()
      return
    }
    apply(sync: encoded, deferRing: deferRing)
  }

  static func cancel(planId: String) {
    UNUserNotificationCenter.current().removePendingNotificationRequests(
      withIdentifiers: [requestId(planId)])
    UNUserNotificationCenter.current().removeDeliveredNotifications(
      withIdentifiers: [requestId(planId)])
  }

  private static func apply(sync: Data, deferRing: Bool) {
    var clocks: [(String, Int64, Bool)] = []
    var cancelled: [String] = []
    var plays: [(String, String, String)] = []
    for field in ProtoWalk.fields(sync) {
      if field.number == 1 {
        var planId = ""
        var at: Int64 = 0
        var audible = false
        for inner in ProtoWalk.fields(field.bytes) {
          if inner.number == 1 { planId = ProtoWalk.string(inner) }
          if inner.number == 2 { at = Int64(bitPattern: inner.varint) }
          if inner.number == 3 { audible = inner.varint != 0 }
        }
        if !planId.isEmpty { clocks.append((planId, at, audible)) }
      }
      if field.number == 2 {
        var planId = ""
        var title = "Lock-In"
        var body = "Alarm"
        for inner in ProtoWalk.fields(field.bytes) {
          if inner.number == 1 { planId = ProtoWalk.string(inner) }
          if inner.number == 2 {
            for ring in ProtoWalk.fields(inner.bytes) {
              if ring.number == 2 { title = ProtoWalk.string(ring) }
              if ring.number == 3 { body = ProtoWalk.string(ring) }
            }
          }
        }
        plays.append((planId, title, body))
      }
      if field.number == 3 { cancelled.append(ProtoWalk.string(field)) }
    }
    let center = UNUserNotificationCenter.current()
    center.removePendingNotificationRequests(withIdentifiers: cancelled.map(requestId))
    for clock in clocks {
      schedule(planId: clock.0, atUnixMs: clock.1, audible: clock.2 && !deferRing)
    }
    if !deferRing {
      for play in plays {
        fireNow(planId: play.0, title: play.1, body: play.2)
      }
    }
  }

  private static func scheduleFromPlansFile() {
    guard let data = try? UniFfi.readAlarmPlans(filesDir: PolicyFiles.directory()) else { return }
    for field in ProtoWalk.fields(data) where field.number == 1 {
      var id = ""
      var interval: Int64 = 300_000
      var enabled = true
      var title = "Lock-In"
      var body = "Alarm"
      for inner in ProtoWalk.fields(field.bytes) {
        if inner.number == 1 { id = ProtoWalk.string(inner) }
        if inner.number == 2 { interval = Int64(bitPattern: inner.varint) }
        if inner.number == 8 { enabled = inner.varint != 0 }
        if inner.number == 5 {
          for ring in ProtoWalk.fields(inner.bytes) {
            if ring.number == 2 { title = ProtoWalk.string(ring) }
            if ring.number == 3 { body = ProtoWalk.string(ring) }
          }
        }
      }
      guard enabled, !id.isEmpty else {
        cancel(planId: id)
        continue
      }
      let at = Int64(Date().timeIntervalSince1970 * 1000) + max(interval, 60_000)
      schedule(planId: id, atUnixMs: at, audible: true, title: title, body: body)
    }
  }

  private static func schedule(
    planId: String, atUnixMs: Int64, audible: Bool, title: String = "Lock-In", body: String = "Alarm"
  ) {
    let delay = max(1, TimeInterval(atUnixMs) / 1000 - Date().timeIntervalSince1970)
    let content = UNMutableNotificationContent()
    content.title = title
    content.body = body
    content.sound = audible ? .default : nil
    content.userInfo = ["planId": planId]
    let trigger = UNTimeIntervalNotificationTrigger(timeInterval: delay, repeats: false)
    let request = UNNotificationRequest(
      identifier: requestId(planId), content: content, trigger: trigger)
    UNUserNotificationCenter.current().add(request)
  }

  private static func fireNow(planId: String, title: String, body: String) {
    schedule(
      planId: planId,
      atUnixMs: Int64(Date().timeIntervalSince1970 * 1000) + 1_000,
      audible: true,
      title: title,
      body: body)
  }

  private static func requestId(_ planId: String) -> String { "lockin.alarm.\(planId)" }
}
