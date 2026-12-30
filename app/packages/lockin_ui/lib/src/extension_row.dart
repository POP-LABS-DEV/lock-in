/// Standard warning shown on work-in-progress / untested features.
const wipFeatureWarning =
    'WIP — Untested feature. Most likely will not work as expected and can '
    'lead to dangerous bugs (broken enforcement, unintended lockouts, or '
    'crashes). Do not enable unless you know what you are doing.';

/// One extension on the Installed desk or in the Browse catalog.
///
/// Builtins and the phone skin stay locked: no Remove, no edit, no Install.
class ExtensionRow {
  const ExtensionRow({
    required this.id,
    required this.name,
    required this.version,
    required this.origin,
    this.classLabel = '',
    this.permissions = '',
    this.description = '',
    this.removable = false,
    this.walkOn,
    this.precision = '',
    this.namidaBlockAll,
    this.namidaNoVideo,
    this.signalNames = const [],
    this.packageCount = 0,
    this.hasSettings = false,
    this.wip = false,
    this.wipNote = '',
  });

  final String id;
  final String name;
  final String version;
  final String origin;
  final String classLabel;
  final String permissions;
  final String description;
  final bool removable;

  /// Null hides the address-bar switch. True means that browser walk is on.
  final bool? walkOn;

  /// Installed weight precision, when this row is Adult screen check.
  final String precision;

  /// Null hides the Namida download switch. True means block all downloads.
  final bool? namidaBlockAll;

  /// True when Namida YouTube is pinned to audio. Null when this row is not Namida.
  final bool? namidaNoVideo;

  /// Human-readable names of signals this extension publishes to rules.
  final List<String> signalNames;

  /// Number of Android packages covered by this pack (for example, browser forks).
  final int packageCount;

  /// True when the extension exposes a dedicated settings screen when installed.
  final bool hasSettings;

  /// True when this extension is work-in-progress / untested and should display a WIP warning.
  final bool wip;

  /// Optional extra context appended to [wipFeatureWarning].
  final String wipNote;
}
