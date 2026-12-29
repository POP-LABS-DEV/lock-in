/// What the buddy pages need from a live relay session.
abstract class BuddyChannel {
  bool get linked;
  bool get devServer;
  String? get code;
  bool get sharesAllowed;

  Future<void> showCode();

  Future<void> enterCode(String raw);

  Future<void> push();

  Future<void> approve({required String requestId, required int minutes});

  Future<void> deny({required String requestId});
}
