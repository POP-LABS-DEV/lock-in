import BackgroundTasks
import XCTest

@testable import lockin_enforcer

final class RunnerTests: XCTestCase {
  func testBackgroundSyncRegisterIsIdempotent() {
    BackgroundSyncIos.register()
    XCTAssertTrue(BackgroundSyncIos.isRegistered)
    BackgroundSyncIos.register()
    BackgroundSyncIos.register()
    XCTAssertTrue(BackgroundSyncIos.isRegistered)
    XCTAssertEqual(BackgroundSyncIos.taskId, "chrisalexanderpop.lockin.app.refresh")
  }

  func testDeviceHostUnsupportedMethodsFailClosed() {
    let host = DeviceHostIos()
    XCTAssertEqual(try host.nfcReader(), "missing")
    XCTAssertThrowsError(try host.requestBrowserRole()) { error in
      XCTAssertEqual((error as? DevicePigeonError)?.code, "unsupported")
    }
    XCTAssertThrowsError(try host.netSetForceSlot(on: true)) { error in
      XCTAssertEqual((error as? DevicePigeonError)?.code, "unsupported")
    }
    XCTAssertThrowsError(try host.netSetCoexist(on: true)) { error in
      XCTAssertEqual((error as? DevicePigeonError)?.code, "unsupported")
    }
  }

  func testSafariHeartbeatFreshnessAndContentBlockerJson() {
    let now = Int64(Date().timeIntervalSince1970 * 1000)
    XCTAssertTrue(IosHeartbeat.isFresh(stamp: now - 1_000, nowMs: now))
    XCTAssertFalse(IosHeartbeat.isFresh(stamp: now - 120_000, nowMs: now))
    let json = String(data: IosContentBlocker.json(hosts: ["YouTube.com"]), encoding: .utf8) ?? ""
    XCTAssertTrue(json.contains("youtube.com"))
    let empty = String(data: IosContentBlocker.json(hosts: []), encoding: .utf8) ?? ""
    XCTAssertTrue(empty.contains("ignore-previous-rules"))
  }

  func testTunnelFilesDoNotInventASeedOrBundle() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(
      "lockin-runner-tests-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: dir) }
    XCTAssertTrue(TunnelFilesIos.loadBundle(from: [dir]).isEmpty)
    LockInKeychain.delete(LockInKeychain.seedAccount)
    XCTAssertNil(TunnelFilesIos.loadSeed(from: dir))
    try Data(repeating: 0, count: 32).write(to: dir.appendingPathComponent(TunnelFilesIos.seedName))
    XCTAssertNil(TunnelFilesIos.loadSeed(from: dir))
  }

  func testShieldMapperMatchesActiveBlockKeys() {
    let records = [
      ShieldMapper.TokenRecord(
        selector: "instagram", bundleId: "com.burbn.instagram", displayName: "Instagram",
        token: Data([1])),
      ShieldMapper.TokenRecord(
        selector: "youtube", bundleId: "com.google.ios.youtube", displayName: "YouTube",
        token: Data([2])),
    ]
    let matched = ShieldMapper.matchedRecords(
      records: records,
      blocked: ["instagram"],
      catalog: ["instagram": ["com.burbn.instagram"], "youtube": ["com.google.ios.youtube"]])
    XCTAssertEqual(matched.map(\.selector), ["instagram"])
  }
}
