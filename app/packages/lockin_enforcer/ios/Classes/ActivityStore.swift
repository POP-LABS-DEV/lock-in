import Foundation

final class ActivityStore {
  static let shared = ActivityStore()

  func recordGrant(_ grant: Data) {
    append("grant", grant)
  }

  func noteBlockAnswer(id: String, why: String) {
    append("answer", Data("\(id)\t\(why)".utf8))
  }

  func writeReflection(_ text: String) {
    append("reflection", Data(text.utf8))
  }

  func read() -> Data {
    (try? Data(contentsOf: PolicyFiles.url("activity.log"))) ?? Data()
  }

  private func append(_ kind: String, _ payload: Data) {
    guard let url = try? PolicyFiles.url("activity.log") else { return }
    var line = Data("\(kind)\t".utf8)
    line.append(payload)
    line.append(0x0a)
    if FileManager.default.fileExists(atPath: url.path) {
      if let handle = try? FileHandle(forWritingTo: url) {
        defer { try? handle.close() }
        _ = try? handle.seekToEnd()
        try? handle.write(contentsOf: line)
      }
      PolicyFiles.excludeFromBackup(url)
    } else {
      try? PolicyFiles.writeProtected(line, to: url)
    }
  }
}
