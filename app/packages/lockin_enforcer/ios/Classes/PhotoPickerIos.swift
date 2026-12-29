import Foundation
import PhotosUI
import UIKit
import UniformTypeIdentifiers

enum PhotoPickerIos {
  static let cap = 8

  @MainActor
  static func pick() async -> [String] {
    guard let root = UIApplication.shared.connectedScenes
      .compactMap({ $0 as? UIWindowScene })
      .flatMap(\.windows)
      .first(where: \.isKeyWindow)?
      .rootViewController
    else { return [] }
    var config = PHPickerConfiguration(photoLibrary: .shared())
    config.filter = .images
    config.selectionLimit = cap
    let picker = PHPickerViewController(configuration: config)
    let results: [PHPickerResult] = await withCheckedContinuation { continuation in
      let delegate = PickerDelegate { picked in
        continuation.resume(returning: picked)
      }
      picker.delegate = delegate
      objc_setAssociatedObject(picker, &PickerDelegate.key, delegate, .OBJC_ASSOCIATION_RETAIN)
      root.present(picker, animated: true)
    }
    var ids: [String] = []
    for result in results.prefix(cap) {
      if let id = await store(result) { ids.append(id) }
    }
    return ids
  }

  static func drop(id: String) {
    guard imageIdOk(id), let dir = try? directory() else { return }
    try? FileManager.default.removeItem(at: dir.appendingPathComponent(id))
  }

  private static func store(_ result: PHPickerResult) async -> String? {
    let data: Data? = await withCheckedContinuation { continuation in
      result.itemProvider.loadDataRepresentation(forTypeIdentifier: UTType.image.identifier) {
        data, _ in
        continuation.resume(returning: data)
      }
    }
    guard let data, !data.isEmpty, data.count <= 8 * 1024 * 1024, UIImage(data: data) != nil
    else { return nil }
    let id = "img" + String(UInt64(Date().timeIntervalSince1970 * 1_000_000), radix: 36)
    guard imageIdOk(id), let dir = try? directory() else { return nil }
    try? PolicyFiles.writeProtected(data, to: dir.appendingPathComponent(id))
    return id
  }

  private static func directory() throws -> URL {
    let dir = URL(fileURLWithPath: try PolicyFiles.directory()).appendingPathComponent(
      "block-screen", isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    PolicyFiles.excludeFromBackup(dir)
    return dir
  }

  private static func imageIdOk(_ id: String) -> Bool {
    id.range(of: "^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$", options: .regularExpression) != nil
  }
}

private final class PickerDelegate: NSObject, PHPickerViewControllerDelegate {
  static var key: UInt8 = 0
  let finish: ([PHPickerResult]) -> Void
  private var done = false

  init(finish: @escaping ([PHPickerResult]) -> Void) {
    self.finish = finish
  }

  func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
    picker.dismiss(animated: true)
    guard !done else { return }
    done = true
    finish(results)
  }
}
