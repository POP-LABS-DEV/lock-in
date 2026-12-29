/// Represents the enforcement status for a single path.
enum EnforcementStatus {
  /// Available and will enforce.
  available,

  /// Available but fallback only (e.g., require_extension is off).
  fallback,

  /// Not available.
  unavailable,
}

/// Computed enforcement badges for the current rule preview.
class EnforcementBadges {
  const EnforcementBadges({
    required this.extension,
    required this.webView,
    required this.network,
    required this.extensionTooltip,
    required this.webViewTooltip,
    required this.networkTooltip,
  });

  final EnforcementStatus extension;
  final EnforcementStatus webView;
  final EnforcementStatus network;
  final String extensionTooltip;
  final String webViewTooltip;
  final String networkTooltip;

  /// Creates badges indicating no web targets in the rule.
  factory EnforcementBadges.noWebTargets() {
    return const EnforcementBadges(
      extension: EnforcementStatus.unavailable,
      webView: EnforcementStatus.unavailable,
      network: EnforcementStatus.unavailable,
      extensionTooltip: 'No web targets in this rule',
      webViewTooltip: 'No web targets in this rule',
      networkTooltip: 'No web targets in this rule',
    );
  }
}

extension EnforcementStatusX on EnforcementStatus {
  String get icon {
    switch (this) {
      case EnforcementStatus.available:
        return '✅';
      case EnforcementStatus.fallback:
        return '⚠️';
      case EnforcementStatus.unavailable:
        return '❌';
    }
  }

  String get label {
    switch (this) {
      case EnforcementStatus.available:
        return 'Available';
      case EnforcementStatus.fallback:
        return 'Fallback';
      case EnforcementStatus.unavailable:
        return 'Unavailable';
    }
  }
}
