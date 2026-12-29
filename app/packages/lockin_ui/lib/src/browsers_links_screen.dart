import 'dart:async';

import 'package:flutter/material.dart';

import 'colors.dart';
import 'link_open_screen.dart';
import 'lockin_card.dart';
import 'lockin_list.dart';
import 'lockin_scaffold.dart';
import 'notice_banner.dart';
import 'section_label.dart';
import 'segmented_choice.dart';
import 'settings_row.dart';
import 'type.dart';

enum BrowserChoice { chooser, fixed }

enum PrivateMode { off, on, ask }

/// Extension connection status per browser.
class BrowserExtensionStatus {
  const BrowserExtensionStatus({
    required this.appId,
    required this.name,
    required this.status,
    required this.extensionVersion,
    required this.privateBrowsingSupported,
    required this.privateBrowsingGranted,
    required this.dnrSupported,
    required this.dnrWithHostAccess,
    required this.offscreenDocuments,
    required this.capabilitiesReceivedAt,
    required this.capabilitiesReceived,
    this.detail = '',
  });

  final String appId;
  final String name;
  final BrowserExtensionConnectionStatus status;
  final String extensionVersion;
  final bool privateBrowsingSupported;
  final bool privateBrowsingGranted;
  final bool dnrSupported;
  final bool dnrWithHostAccess;
  final bool offscreenDocuments;
  final DateTime capabilitiesReceivedAt;
  final bool capabilitiesReceived;

  /// Quiet note such as "Last seen 4 min ago". Empty when the link is current.
  final String detail;
}

/// Extension connection status enum.
enum BrowserExtensionConnectionStatus { connected, stale, missing, unsupported }

/// A package this device remembered as a browser that is not in the catalog.
class RememberedBrowser {
  const RememberedBrowser({
    required this.appId,
    required this.name,
    required this.reason,
  });

  final String appId;
  final String name;
  final String reason;
}

/// Platform browser list for the extension support info sheet.
class ExtensionBrowserSupportInfo {
  const ExtensionBrowserSupportInfo({
    required this.supported,
    this.curated = const [],
    this.unsupported = const [],
    this.note = '',
    this.unsupportedReason =
        'These browsers do not support extensions on this platform.',
  });

  final List<String> supported;
  final List<String> curated;
  final List<String> unsupported;
  final String note;
  final String unsupportedReason;
}

/// Default browser, link interception, and in-app web view URLs.
class BrowsersLinksScreen extends StatelessWidget {
  const BrowsersLinksScreen({
    super.key,
    required this.choice,
    required this.privateMode,
    required this.readWebViews,
    this.requireExtension = false,
    this.forceSafeSearch = false,
    this.youtubeRestrictedMode = false,
    this.firefoxExtensionMissing = false,
    this.extensionBundled = false,
    required this.browsers,
    required this.browserAppId,
    required this.roleHeld,
    this.fault,
    this.onBack,
    this.onChoice,
    this.onBrowser,
    this.onPrivate,
    this.onReadWebViews,
    this.onRequireExtension,
    this.onForceSafeSearch,
    this.onYoutubeRestrictedMode,
    this.onExport,
    this.onRequestRole,
    this.extensionStatuses = const [],
    this.onOpenExtensionSettings,
    this.remembered = const [],
    this.onForgetRemembered,
    this.browserSupportInfo,
  });

  final BrowserChoice choice;
  final PrivateMode privateMode;
  final bool readWebViews;
  final bool requireExtension;
  final bool forceSafeSearch;
  final bool youtubeRestrictedMode;
  final bool firefoxExtensionMissing;

  /// True when a signed .xpi ships in the APK. Without it the guide shows a note
  /// instead of the export button.
  final bool extensionBundled;
  final List<LinkBrowserOption> browsers;
  final String browserAppId;
  final bool roleHeld;
  final String? fault;
  final VoidCallback? onBack;
  final ValueChanged<BrowserChoice>? onChoice;
  final ValueChanged<String>? onBrowser;
  final ValueChanged<PrivateMode>? onPrivate;
  final ValueChanged<bool>? onReadWebViews;
  final ValueChanged<bool>? onRequireExtension;
  final ValueChanged<bool>? onForceSafeSearch;
  final ValueChanged<bool>? onYoutubeRestrictedMode;

  /// Copies the bundled .xpi to Downloads. Returns the toast message on success,
  /// or null when the export failed.
  final Future<String?> Function()? onExport;
  final VoidCallback? onRequestRole;

  /// Per-browser extension status (connection, capabilities, private browsing).
  final List<BrowserExtensionStatus> extensionStatuses;

  /// Opens the extension settings page for a browser (e.g., Firefox private browsing permission).
  final ValueChanged<String>? onOpenExtensionSettings;

  /// Unsupported browsers this device already classified.
  final List<RememberedBrowser> remembered;

  /// Forgets one remembered package. The host runs the edit challenge when locked.
  final ValueChanged<String>? onForgetRemembered;

  /// Supported and unsupported browsers for the Lock-In extension on this platform.
  final ExtensionBrowserSupportInfo? browserSupportInfo;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final faultText = fault;
    final pickBrowser = onBrowser;
    return LockinScaffold(
      title: 'Browsers and links',
      onBack: onBack,
      body: LockinList(
        children: [
          if (faultText != null && faultText.isNotEmpty)
            NoticeBanner(message: faultText, tone: NoticeTone.warning),
          SettingsRow(
            icon: Icons.language_rounded,
            title: 'Default browser',
            subtitle: roleHeld
                ? 'Lock-In is the default browser'
                : 'Not the default browser',
            badge: roleHeld ? 'Default' : null,
            chevron: !roleHeld,
            onTap: roleHeld ? null : onRequestRole,
          ),
          const SectionLabel(text: 'Browser'),
          SegmentedChoice(
            options: const [
              SegmentOption(id: 'chooser', label: 'Chooser'),
              SegmentOption(id: 'fixed', label: 'Fixed'),
            ],
            selectedId: choice == BrowserChoice.fixed ? 'fixed' : 'chooser',
            onSelected: onChoice == null
                ? null
                : (id) => onChoice!(
                    id == 'fixed' ? BrowserChoice.fixed : BrowserChoice.chooser,
                  ),
          ),
          if (choice == BrowserChoice.fixed) ...[
            if (browsers.isEmpty)
              Text(
                'No catalog browser is installed.',
                style: LockinType.body(palette),
              )
            else
              for (final browser in browsers)
                _BrowserPick(
                  name: browser.name,
                  selected: browser.appId == browserAppId,
                  onTap: pickBrowser == null
                      ? null
                      : () => pickBrowser(browser.appId),
                ),
          ],
          const SectionLabel(text: 'Private'),
          SegmentedChoice(
            options: const [
              SegmentOption(id: 'off', label: 'Off'),
              SegmentOption(id: 'on', label: 'On'),
              SegmentOption(id: 'ask', label: 'Ask'),
            ],
            selectedId: switch (privateMode) {
              PrivateMode.off => 'off',
              PrivateMode.on => 'on',
              PrivateMode.ask => 'ask',
            },
            onSelected: onPrivate == null
                ? null
                : (id) => onPrivate!(switch (id) {
                    'on' => PrivateMode.on,
                    'ask' => PrivateMode.ask,
                    _ => PrivateMode.off,
                  }),
          ),
          const SectionLabel(text: 'In-app pages'),
          SettingsRow(
            icon: Icons.web_asset_rounded,
            title: 'Web view URLs',
            subtitle: readWebViews
                ? 'A site rule applies inside an in-app web view.'
                : 'Off. In-app web views are not read.',
            switchValue: readWebViews,
            onSwitch: onReadWebViews,
          ),
          const SectionLabel(text: 'Search'),
          SettingsRow(
            icon: Icons.manage_search_rounded,
            title: 'Force Safe Search',
            subtitle: forceSafeSearch
                ? 'Strict filtering on supported search engines'
                : 'Off. Search settings stay as chosen in each engine.',
            switchValue: forceSafeSearch,
            onSwitch: onForceSafeSearch,
          ),
          SettingsRow(
            icon: Icons.video_library_outlined,
            title: 'YouTube Restricted Mode',
            subtitle: youtubeRestrictedMode
                ? 'Filters YouTube videos and search results'
                : 'Off. YouTube is not restricted by Lock-In.',
            switchValue: youtubeRestrictedMode,
            onSwitch: onYoutubeRestrictedMode,
          ),
          const SectionLabel(text: 'Extension'),
          SettingsRow(
            icon: Icons.extension_rounded,
            title: 'Block browsers without the extension',
            subtitle: requireExtension
                ? 'Same as the Browser extension rule. Sites stay blocked until the extension is connected and can protect private windows.'
                : 'Off. Same as turning off the Browser extension rule.',
            switchValue: requireExtension,
            onSwitch: onRequireExtension,
          ),
          if (browserSupportInfo != null)
            SettingsRow(
              icon: Icons.info_outline_rounded,
              title: 'Supported Browsers',
              subtitle: browserSupportInfo!.note.isNotEmpty
                  ? browserSupportInfo!.note
                  : 'See which browsers support the Lock-In extension.',
              chevron: true,
              onTap: () => unawaited(
                _showSupportedBrowsersSheet(context, browserSupportInfo!),
              ),
            ),
          if (extensionStatuses.isNotEmpty) ...[
            const SizedBox(height: LockinSpace.xs),
            for (final status in extensionStatuses)
              _BrowserExtensionStatusCard(
                status: status,
                requireExtension: requireExtension,
                onOpenSettings: onOpenExtensionSettings,
              ),
          ],
          if (firefoxExtensionMissing)
            _ExtensionGuide(bundled: extensionBundled, onExport: onExport),
          if (remembered.isNotEmpty) ...[
            const SectionLabel(text: 'Unsupported'),
            for (final browser in remembered)
              SettingsRow(
                icon: Icons.block_rounded,
                title: browser.name,
                subtitle: browser.reason,
                trailing: TextButton(
                  onPressed: onForgetRemembered == null
                      ? null
                      : () => onForgetRemembered!(browser.appId),
                  child: const Text('Forget'),
                ),
              ),
          ],
        ],
      ),
    );
  }
}

/// Per-browser extension status card showing connection, capabilities, and private browsing.
class _BrowserExtensionStatusCard extends StatelessWidget {
  const _BrowserExtensionStatusCard({
    required this.status,
    required this.requireExtension,
    this.onOpenSettings,
  });

  final BrowserExtensionStatus status;
  final bool requireExtension;
  final ValueChanged<String>? onOpenSettings;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final isConnected =
        status.status == BrowserExtensionConnectionStatus.connected;
    final isMissing = status.status == BrowserExtensionConnectionStatus.missing;
    final isUnsupported =
        status.status == BrowserExtensionConnectionStatus.unsupported;

    Color statusColor;
    String statusText;
    IconData statusIcon;

    switch (status.status) {
      case BrowserExtensionConnectionStatus.connected:
        statusColor = palette.accent;
        statusText = 'Connected';
        statusIcon = Icons.check_circle_rounded;
        break;
      case BrowserExtensionConnectionStatus.stale:
        statusColor = Colors.amber;
        statusText = 'Stale (heartbeat missed)';
        statusIcon = Icons.schedule_rounded;
        break;
      case BrowserExtensionConnectionStatus.missing:
        statusColor = Colors.redAccent;
        statusText = 'Not connected';
        statusIcon = Icons.error_rounded;
        break;
      case BrowserExtensionConnectionStatus.unsupported:
        statusColor = palette.text.withValues(alpha: 0.5);
        statusText = 'Unsupported';
        statusIcon = Icons.block_rounded;
        break;
    }

    final capabilities = <Widget>[
      _CapabilityChip(
        label: 'Private',
        enabled: status.privateBrowsingGranted,
        supported: status.privateBrowsingSupported,
        icon: Icons.lock_rounded,
        capabilitiesReceived: status.capabilitiesReceived,
        tooltip: status.capabilitiesReceived
            ? null
            : 'Waiting for capability report...',
      ),
      _CapabilityChip(
        label: 'DNR',
        enabled: status.dnrSupported,
        supported: true,
        icon: Icons.shield_rounded,
        capabilitiesReceived: status.capabilitiesReceived,
        tooltip: status.capabilitiesReceived
            ? null
            : 'Waiting for capability report...',
      ),
      _CapabilityChip(
        label: 'DNR+Host',
        enabled: status.dnrWithHostAccess,
        supported: true,
        icon: Icons.shield_moon_rounded,
        capabilitiesReceived: status.capabilitiesReceived,
        tooltip: status.capabilitiesReceived
            ? null
            : 'Waiting for capability report...',
      ),
      if (status.offscreenDocuments)
        _CapabilityChip(
          label: 'Offscreen',
          enabled: true,
          supported: true,
          icon: Icons.window_rounded,
          capabilitiesReceived: status.capabilitiesReceived,
          tooltip: status.capabilitiesReceived
              ? null
              : 'Waiting for capability report...',
        ),
    ];

    return LockinCard(
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(status.name, style: LockinType.title(palette)),
                    if (status.extensionVersion.isNotEmpty)
                      Text(
                        'v${status.extensionVersion}',
                        style: LockinType.caption(
                          palette,
                        ).copyWith(color: palette.text.withValues(alpha: 0.7)),
                      ),
                    if (status.detail.isNotEmpty)
                      Text(
                        status.detail,
                        style: LockinType.caption(
                          palette,
                        ).copyWith(color: palette.text.withValues(alpha: 0.7)),
                      ),
                  ],
                ),
              ),
              Icon(statusIcon, color: statusColor, size: 24),
              const SizedBox(width: 8),
              Text(
                statusText,
                style: LockinType.body(palette).copyWith(color: statusColor),
              ),
            ],
          ),
          if (!isUnsupported) ...[
            const SizedBox(height: LockinSpace.sm),
            Wrap(spacing: 8, runSpacing: 8, children: capabilities),
          ],
          if (isUnsupported && requireExtension)
            Padding(
              padding: const EdgeInsets.only(top: LockinSpace.sm),
              child: Text(
                'Blocked while "Block browsers without the extension" is on.',
                style: LockinType.body(palette)
                    .copyWith(color: Colors.redAccent),
              ),
            ),
          if (!isConnected && !isUnsupported) ...[
            const SizedBox(height: LockinSpace.sm),
            if (isMissing && onOpenSettings != null)
              Align(
                alignment: Alignment.centerLeft,
                child: TextButton.icon(
                  onPressed: () => onOpenSettings?.call(status.appId),
                  icon: const Icon(Icons.settings_rounded, size: 18),
                  label: const Text('Open extension settings'),
                ),
              ),
            if (requireExtension && isMissing)
              Padding(
                padding: const EdgeInsets.only(top: LockinSpace.xs),
                child: Text(
                  'Sites in this browser stay blocked until the extension connects.',
                  style: LockinType.body(palette)
                      .copyWith(color: Colors.redAccent),
                ),
              ),
          ],
          if (!isUnsupported &&
              requireExtension &&
              (!status.privateBrowsingSupported ||
                  !status.privateBrowsingGranted))
            Padding(
              padding: const EdgeInsets.only(top: LockinSpace.xs),
              child: Text(
                'Sites stay blocked until private-window access is available and granted.',
                style: LockinType.body(palette)
                    .copyWith(color: Colors.redAccent),
              ),
            ),
          if (!isUnsupported &&
              status.privateBrowsingSupported &&
              !status.privateBrowsingGranted &&
              onOpenSettings != null) ...[
            const SizedBox(height: LockinSpace.sm),
            Align(
              alignment: Alignment.centerLeft,
              child: TextButton.icon(
                onPressed: () => onOpenSettings?.call(status.appId),
                icon: const Icon(Icons.lock_open_rounded, size: 18),
                label: const Text('Grant "Run in private windows"'),
              ),
            ),
          ],
        ],
      ),
    );
  }
}

/// Individual capability indicator chip.
class _CapabilityChip extends StatelessWidget {
  const _CapabilityChip({
    required this.label,
    required this.enabled,
    required this.supported,
    required this.icon,
    this.capabilitiesReceived = true,
    this.tooltip,
  });

  final String label;
  final bool enabled;
  final bool supported;
  final IconData icon;
  final bool capabilitiesReceived;
  final String? tooltip;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    Color color;
    Color bgColor;
    if (!capabilitiesReceived) {
      color = palette.text.withValues(alpha: 0.5);
      bgColor = palette.text.withValues(alpha: 0.1);
    } else if (supported) {
      color = enabled ? palette.accent : Colors.redAccent;
      bgColor = enabled
          ? palette.accent.withValues(alpha: 0.15)
          : Colors.redAccent.withValues(alpha: 0.15);
    } else {
      color = palette.text.withValues(alpha: 0.4);
      bgColor = palette.text.withValues(alpha: 0.1);
    }

    Widget chip = Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
      decoration: BoxDecoration(
        color: bgColor,
        borderRadius: BorderRadius.circular(16),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(icon, size: 14, color: color),
          const SizedBox(width: 6),
          Text(
            label,
            style: LockinType.caption(palette)
                .copyWith(color: color, fontWeight: FontWeight.w500),
          ),
        ],
      ),
    );

    if (tooltip != null) {
      chip = Tooltip(message: tooltip!, child: chip);
    }
    return chip;
  }
}

/// The Firefox install steps. The block screen shows the same three lines.
class _ExtensionGuide extends StatefulWidget {
  const _ExtensionGuide({this.bundled = false, this.onExport});

  final bool bundled;
  final Future<String?> Function()? onExport;

  static const _steps = [
    '1. Open Firefox, tap the menu, go to Settings → About Firefox and tap the logo 5 times.',
    '2. Back in Settings, tap "Install extension from file".',
    '3. Pick the Lock-In .xpi.',
  ];

  @override
  State<_ExtensionGuide> createState() => _ExtensionGuideState();
}

class _ExtensionGuideState extends State<_ExtensionGuide> {
  var _exported = false;
  String? _exportedMessage;

  Future<void> _export() async {
    final message = await widget.onExport?.call();
    if (message == null || !mounted) return;
    setState(() {
      _exported = true;
      _exportedMessage = message;
    });
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final export = widget.onExport;
    final steps = _exported
        ? [
            ..._ExtensionGuide._steps.take(2),
            '3. Pick the file from Downloads.',
          ]
        : _ExtensionGuide._steps;
    return LockinCard(
      sideBar: palette.accent,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            'Install the Lock-In extension',
            style: LockinType.title(palette),
          ),
          const SizedBox(height: LockinSpace.sm),
          for (final step in steps)
            Padding(
              padding: const EdgeInsets.only(bottom: LockinSpace.xs),
              child: Text(
                step,
                style: LockinType.body(palette)
                    .copyWith(color: palette.text.withValues(alpha: 0.88)),
              ),
            ),
          if (_exportedMessage != null) ...[
            const SizedBox(height: LockinSpace.xs),
            Text(
              _exportedMessage!,
              style: LockinType.body(palette).copyWith(color: palette.accent),
            ),
          ],
          const SizedBox(height: LockinSpace.sm),
          if (widget.bundled)
            Align(
              alignment: Alignment.centerLeft,
              child: TextButton(
                onPressed: export == null ? null : () => unawaited(_export()),
                child: const Text('Export .xpi to Downloads'),
              ),
            )
          else
            Text(
              'Extension file not bundled — contact developer',
              style: LockinType.body(palette),
            ),
        ],
      ),
    );
  }
}

class _BrowserPick extends StatelessWidget {
  const _BrowserPick({required this.name, required this.selected, this.onTap});

  final String name;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      onTap: onTap,
      selected: selected,
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
      child: Row(
        children: [
          Expanded(child: Text(name, style: LockinType.title(palette))),
          if (selected) Icon(Icons.check_rounded, color: palette.text),
        ],
      ),
    );
  }
}

Future<void> _showSupportedBrowsersSheet(
  BuildContext context,
  ExtensionBrowserSupportInfo info,
) {
  return showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    backgroundColor: LockinPalette.of(context).surface,
    shape: const RoundedRectangleBorder(
      borderRadius: BorderRadius.vertical(top: Radius.circular(20)),
    ),
    builder: (context) {
      final palette = LockinPalette.of(context);
      return SafeArea(
        child: ConstrainedBox(
          constraints: BoxConstraints(
            maxHeight: MediaQuery.sizeOf(context).height * 0.78,
          ),
          child: SingleChildScrollView(
            padding: const EdgeInsets.fromLTRB(20, 16, 20, 24),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        'Supported Browsers',
                        style: LockinType.title(palette),
                      ),
                    ),
                    IconButton(
                      onPressed: () => Navigator.of(context).pop(),
                      icon: const Icon(Icons.close_rounded),
                      tooltip: 'Close',
                    ),
                  ],
                ),
                const SizedBox(height: 6),
                Text(
                  'The Lock-In browser extension enforces site rules, keyword filters, and private-window protection inside browsers that support extensions.',
                  style: LockinType.body(palette),
                ),
                if (info.supported.isNotEmpty) ...[
                  const SizedBox(height: 16),
                  const SectionLabel(text: 'Full Extension Support'),
                  const SizedBox(height: 8),
                  _BrowserChipWrap(
                    names: info.supported,
                    icon: Icons.check_circle_outline_rounded,
                    color: palette.accent,
                  ),
                ],
                if (info.curated.isNotEmpty) ...[
                  const SizedBox(height: 16),
                  const SectionLabel(text: 'Curated Store Only'),
                  const SizedBox(height: 8),
                  _BrowserChipWrap(
                    names: info.curated,
                    icon: Icons.schedule_rounded,
                    color: palette.muted,
                  ),
                ],
                if (info.unsupported.isNotEmpty) ...[
                  const SizedBox(height: 16),
                  const SectionLabel(text: 'Not Supported'),
                  const SizedBox(height: 6),
                  Text(
                    info.unsupportedReason,
                    style: LockinType.caption(palette),
                  ),
                  const SizedBox(height: 8),
                  _BrowserChipWrap(
                    names: info.unsupported,
                    icon: Icons.block_rounded,
                    color: palette.danger,
                  ),
                ],
              ],
            ),
          ),
        ),
      );
    },
  );
}

class _BrowserChipWrap extends StatelessWidget {
  const _BrowserChipWrap({
    required this.names,
    required this.icon,
    required this.color,
  });

  final List<String> names;
  final IconData icon;
  final Color color;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Wrap(
      spacing: 8,
      runSpacing: 8,
      children: [
        for (final name in names)
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
            decoration: BoxDecoration(
              color: color.withValues(alpha: 0.12),
              borderRadius: BorderRadius.circular(14),
              border: Border.all(color: color.withValues(alpha: 0.3)),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(icon, size: 14, color: color),
                const SizedBox(width: 6),
                Text(
                  name,
                  style: LockinType.caption(
                    palette,
                  ).copyWith(color: palette.text, fontWeight: FontWeight.w500),
                ),
              ],
            ),
          ),
      ],
    );
  }
}
