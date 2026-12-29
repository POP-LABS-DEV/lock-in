import Foundation

/// Downloads subscribed site lists into the App Group and indexes them with lockin-ffi.
enum SiteListSyncIos {
  private static let maxBytes = 26_214_400

  static func sync() {
    guard let dir = try? PolicyFiles.directory() else { return }
    UniFfi.noteSiteListDir(dir: dir)
    let bundleURL = URL(fileURLWithPath: dir).appendingPathComponent("policy_bundle.pb")
    let bundle = (try? Data(contentsOf: bundleURL)) ?? Data()
    let ids = ProtoWalk.enabledExtensionIds(bundle)
    let listDir = URL(fileURLWithPath: dir).appendingPathComponent("site-lists", isDirectory: true)
    try? FileManager.default.createDirectory(at: listDir, withIntermediateDirectories: true)
    PolicyFiles.excludeFromBackup(listDir)
    let now = Int64(Date().timeIntervalSince1970 * 1000)
    for id in ids where id.hasPrefix("lock-in.extension.list.") {
      let urlText = UniFfi.siteListUrl(extensionId: id)
      guard !urlText.isEmpty, let url = URL(string: urlText), url.scheme == "https" else { continue }
      let slug = String(id.dropFirst("lock-in.extension.list.".count))
      let body = listDir.appendingPathComponent("\(slug).body.tmp")
      do {
        let data = try download(url)
        try PolicyFiles.writeProtected(data, to: body)
        _ = try UniFfi.syncBlocklist(filesDir: dir, id: slug, error: "", nowUnixMs: now)
      } catch {
        _ = try? UniFfi.syncBlocklist(
          filesDir: dir, id: slug, error: error.localizedDescription, nowUnixMs: now)
      }
    }
    SafariProjection.publishFromStore()
  }

  private static func download(_ url: URL) throws -> Data {
    var request = URLRequest(url: url)
    request.timeoutInterval = 30
    request.cachePolicy = .reloadIgnoringLocalCacheData
    let box = DispatchSemaphore(value: 0)
    var result: Result<Data, Error> = .failure(
      NSError(domain: "SiteListSyncIos", code: 1, userInfo: [NSLocalizedDescriptionKey: "timeout"]))
    let task = URLSession.shared.dataTask(with: request) { data, response, error in
      defer { box.signal() }
      if let error {
        result = .failure(error)
        return
      }
      guard let http = response as? HTTPURLResponse, (200..<300).contains(http.statusCode),
        let data, data.count <= maxBytes
      else {
        result = .failure(
          NSError(
            domain: "SiteListSyncIos", code: 2,
            userInfo: [NSLocalizedDescriptionKey: "site list download refused"]))
        return
      }
      result = .success(data)
    }
    task.resume()
    _ = box.wait(timeout: .now() + 35)
    return try result.get()
  }
}
