import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

/// Computes enforcement badges for a rule preview.
///
/// [flow] - The flow being previewed.
/// [bundle] - The policy bundle containing WebConfig and commitment.
/// [browserRegistrations] - Browser registrations from the device.
/// [permissions] - Device permissions (VPN, accessibility, etc.).
/// [browserCapabilities] - Optional capability reports per browser appId.
EnforcementBadges computeEnforcementBadges({
  required Flow flow,
  required PolicyBundle bundle,
  required BrowserRegistrations browserRegistrations,
  required PermissionBits? permissions,
  Map<String, CapabilityReport>? browserCapabilities,
}) {
  // Check if the flow has any web targets (host, list, or category kinds).
  final hasWebTargets = flow.selects.any(
    (select) =>
        select.kind == 'host' ||
        select.kind == 'list' ||
        select.kind == 'category',
  );

  if (!hasWebTargets) {
    return EnforcementBadges.noWebTargets();
  }

  // Get WebConfig from bundle.
  final webConfig = bundle.hasWeb() ? bundle.web : WebConfig();

  // Get NetworkProtections from active commitment level.
  NetworkProtections? networkProtections;
  if (bundle.hasCommitment() && bundle.commitment.levels.isNotEmpty) {
    final commitment = bundle.commitment;
    final id = commitment.activeLevelId;
    final level = commitment.levels.firstWhere(
      (item) => id.isEmpty || item.id == id,
      orElse: () => commitment.levels.first,
    );
    if (level.hasProtections() && level.protections.hasNetwork()) {
      networkProtections = level.protections.network;
    }
  }

  // Compute Extension badge.
  // Extension: Browser registration exists with status=CONNECTED AND dnrSupported=true
  EnforcementStatus extensionStatus = EnforcementStatus.unavailable;
  String extensionTooltip = 'No connected browser extension with DNR support';

  for (final reg in browserRegistrations.browsers) {
    final heard =
        reg.status == BrowserStatus.BROWSER_STATUS_CONNECTED ||
        reg.status == BrowserStatus.BROWSER_STATUS_STALE;
    if (heard) {
      // Missing report: fail closed (unavailable) until caps arrive.
      final caps = browserCapabilities?[reg.appId];
      if (caps?.dnrSupported == true) {
        extensionStatus = EnforcementStatus.available;
        extensionTooltip = 'Browser extension connected with DNR support';
      } else if (caps != null) {
        extensionStatus = EnforcementStatus.fallback;
        extensionTooltip = 'Browser extension connected but DNR not supported';
      } else {
        extensionTooltip =
            'Browser extension connected; waiting for capability report';
      }
      break;
    } else if (reg.status == BrowserStatus.BROWSER_STATUS_FALLBACK) {
      extensionTooltip = 'Browser uses fallback (no extension possible)';
    } else if (reg.status == BrowserStatus.BROWSER_STATUS_INSTALL_PENDING) {
      extensionTooltip = 'Browser extension install pending';
    } else {
      extensionTooltip = 'Browser extension not installed';
    }
  }

  // Compute WebView badge.
  // WebView: WebConfig.read_webview_urls == true AND accessibility service enabled
  EnforcementStatus webViewStatus = EnforcementStatus.unavailable;
  String webViewTooltip = 'WebView URL reading is off';

  if (webConfig.readWebviewUrls) {
    final accessibilityEnabled = permissions?.accessibility ?? false;
    if (accessibilityEnabled) {
      webViewStatus = EnforcementStatus.available;
      webViewTooltip = 'WebView URL reading enabled with accessibility';
    } else {
      webViewStatus = EnforcementStatus.unavailable;
      webViewTooltip = 'WebView URL reading enabled but accessibility is off';
    }
  } else {
    webViewTooltip = 'WebView URL reading is off in settings';
  }

  // Compute Network badge.
  // Network: VPN/DNS active (NetworkProtections) AND browser-extension rule off.
  EnforcementStatus networkStatus = EnforcementStatus.unavailable;
  String networkTooltip = 'Network enforcement not configured';

  final vpnActive = permissions?.vpn ?? false;
  final requireExtension = bundle.flows.any(
    (item) => item.id == 'browser-extension' && item.enabled,
  );

  final dnsOn = !flow.hasBlockAtDns() || flow.blockAtDns;

  if (!dnsOn) {
    networkStatus = EnforcementStatus.unavailable;
    networkTooltip = 'DNS off for this rule; extension/WebView only';
  } else if (vpnActive) {
    if (!requireExtension) {
      networkStatus = EnforcementStatus.fallback;
      networkTooltip =
          'DNS on for this rule; VPN active (browser-extension rule is off)';
    } else {
      networkStatus = EnforcementStatus.available;
      networkTooltip =
          'DNS on for this rule; VPN active with extension requirement';
    }
  } else if (networkProtections?.requireVpn == true) {
    if (!requireExtension) {
      networkStatus = EnforcementStatus.fallback;
      networkTooltip = 'DNS on for this rule; VPN required by policy (browser-extension rule off)';
    } else {
      networkStatus = EnforcementStatus.unavailable;
      networkTooltip =
          'DNS on for this rule; VPN required by policy but not active';
    }
  } else {
    networkTooltip =
        'DNS on for this rule; no VPN active and not required by policy';
  }

  return EnforcementBadges(
    extension: extensionStatus,
    webView: webViewStatus,
    network: networkStatus,
    extensionTooltip: extensionTooltip,
    webViewTooltip: webViewTooltip,
    networkTooltip: networkTooltip,
  );
}
