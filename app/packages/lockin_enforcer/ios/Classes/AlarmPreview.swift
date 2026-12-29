import AVFoundation
import Foundation

enum AlarmPreview {
  private static var player: AVAudioPlayer?

  static func play(soundId: String, volumePercent: Int64) throws {
    stop()
    let url: URL
    if soundId.isEmpty {
      guard let bundled = Bundle.main.url(forResource: "alarm", withExtension: "caf") else {
        throw PigeonError(code: "sound_refused", message: "The default alarm tone is missing.", details: nil)
      }
      url = bundled
    } else {
      guard validSoundId(soundId) else {
        throw PigeonError(code: "sound_refused", message: "That alarm sound id is not allowed.", details: nil)
      }
      url = try PolicyFiles.url("alarm-sounds").appendingPathComponent(soundId)
    }
    let next = try AVAudioPlayer(contentsOf: url)
    next.volume = volumePercent <= 0 ? 1 : Float(min(volumePercent, 100)) / 100
    next.play()
    player = next
  }

  static func stop() {
    player?.stop()
    player = nil
  }

  private static func validSoundId(_ soundId: String) -> Bool {
    let allowed = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-")
    guard let first = soundId.unicodeScalars.first,
      CharacterSet.alphanumerics.contains(first),
      soundId.count <= 64
    else { return false }
    return soundId.unicodeScalars.allSatisfy { allowed.contains($0) }
  }
}
