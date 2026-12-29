import Foundation

final class ContentBlockerRequestHandler: NSObject, NSExtensionRequestHandling {
  func beginRequest(with context: NSExtensionContext) {
    let group = FileManager.default.containerURL(
      forSecurityApplicationGroupIdentifier: "group.chrisalexanderpop.lockin.app")
    let candidates = [
      group?.appendingPathComponent("content-blocker.json"),
      group?.appendingPathComponent("lockin/content-blocker.json"),
      Bundle.main.url(forResource: "blockerList", withExtension: "json"),
    ].compactMap { $0 }
    let url = candidates.first { FileManager.default.fileExists(atPath: $0.path) }
    guard let url, let attachment = NSItemProvider(contentsOf: url) else {
      context.cancelRequest(withError: NSError(domain: "lockin", code: 1))
      return
    }
    let item = NSExtensionItem()
    item.attachments = [attachment]
    context.completeRequest(returningItems: [item], completionHandler: nil)
  }
}
