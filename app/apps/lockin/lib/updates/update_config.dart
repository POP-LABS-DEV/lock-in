/// Compile-time configuration injected via `--dart-define` during release builds.
class UpdateConfig {
  const UpdateConfig({
    required this.repo,
    required this.token,
    required this.pubkeyHex,
    required this.compiledVersion,
    required this.compiledBuild,
  });

  /// Private releases-only GitHub repository (e.g. `Chris-Alexander-Pop/lock-in-releases`).
  final String repo;

  /// Fine-grained GitHub PAT with `Contents: Read-only` scoped strictly to [repo].
  final String token;

  /// Hex-encoded Ed25519 public key matching `catalog/release-pubkey.txt`.
  final String pubkeyHex;

  /// Fallback compiled app version (`LOCKIN_APP_VERSION`).
  final String compiledVersion;

  /// Fallback compiled build number (`LOCKIN_APP_BUILD`).
  final int compiledBuild;

  bool get isConfigured => repo.trim().isNotEmpty && token.trim().isNotEmpty;

  static const UpdateConfig fromEnvironment = UpdateConfig(
    repo: String.fromEnvironment('LOCKIN_UPDATE_REPO'),
    token: String.fromEnvironment('LOCKIN_UPDATE_TOKEN'),
    pubkeyHex: String.fromEnvironment('LOCKIN_UPDATE_PUBKEY'),
    compiledVersion: String.fromEnvironment(
      'LOCKIN_APP_VERSION',
      defaultValue: '2.0.0',
    ),
    compiledBuild: int.fromEnvironment('LOCKIN_APP_BUILD', defaultValue: 4),
  );
}
