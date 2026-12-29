import 'package:flutter/material.dart';

import 'colors.dart';
import 'icon_badge.dart';
import 'lockin_button.dart';
import 'lockin_card.dart';
import 'lockin_list.dart';
import 'lockin_scaffold.dart';
import 'notice_banner.dart';
import 'section_label.dart';
import 'settings_row.dart';
import 'type.dart';

const _noneReason =
    'No allowed browser is installed, and a browser without the Lock-In extension stays blocked unless screen watch is on.';

/// A browser the link screen can hand a link to.
class LinkBrowserOption {
  const LinkBrowserOption({
    required this.appId,
    required this.name,
    required this.privateFromOtherApps,
    this.privateNote,
  });

  final String appId;
  final String name;

  /// The browser opens a private tab when another app asks.
  final bool privateFromOtherApps;
  final String? privateNote;
}

/// Shown when Lock-In is the default browser and a link needs a choice.
class LinkOpenScreen extends StatefulWidget {
  const LinkOpenScreen({
    super.key,
    required this.url,
    required this.browsers,
    required this.onOpen,
    this.initialAppId,
    this.initialPrivate = false,
  });

  final String url;
  final List<LinkBrowserOption> browsers;
  final String? initialAppId;
  final bool initialPrivate;
  final void Function(LinkBrowserOption browser, bool private) onOpen;

  @override
  State<LinkOpenScreen> createState() => _LinkOpenScreenState();
}

class _LinkOpenScreenState extends State<LinkOpenScreen> {
  late String? _appId = widget.initialAppId ?? _firstId;
  late bool _private = widget.initialPrivate;

  String? get _firstId =>
      widget.browsers.isEmpty ? null : widget.browsers.first.appId;

  LinkBrowserOption? get _selected {
    for (final browser in widget.browsers) {
      if (browser.appId == _appId) return browser;
    }
    return null;
  }

  @override
  Widget build(BuildContext context) {
    if (widget.browsers.isEmpty) return _empty(context);
    final palette = LockinPalette.of(context);
    final selected = _selected;
    final privateAllowed = selected?.privateFromOtherApps ?? false;
    final private = _private && privateAllowed;
    return LockinScaffold(
      title: 'Open link',
      footer: SizedBox(
        width: double.infinity,
        child: LockinButton(
          label: 'Open',
          onPressed: selected == null
              ? null
              : () => widget.onOpen(selected, private),
        ),
      ),
      body: LockinList(
        children: [
          LockinCard(
            padding: const EdgeInsets.fromLTRB(14, 14, 16, 14),
            child: Row(
              children: [
                Icon(Icons.link_rounded, size: 19, color: palette.faint),
                const SizedBox(width: LockinSpace.md),
                Expanded(
                  child: Text(
                    widget.url,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.body(palette)
                        .copyWith(color: palette.text.withValues(alpha: 0.88)),
                  ),
                ),
              ],
            ),
          ),
          const SectionLabel(text: 'Open with'),
          for (final browser in widget.browsers)
            _BrowserRow(
              browser: browser,
              selected: browser.appId == _appId,
              onTap: () => setState(() => _appId = browser.appId),
            ),
          const SectionLabel(text: 'Options'),
          SettingsRow(
            icon: Icons.visibility_off_outlined,
            title: 'Private browsing',
            subtitle:
                selected?.privateNote ??
                (privateAllowed
                    ? 'Opens in a private tab.'
                    : 'This browser ignores private requests from other apps.'),
            switchValue: private,
            onSwitch: privateAllowed
                ? (value) => setState(() => _private = value)
                : null,
          ),
        ],
      ),
    );
  }

  Widget _empty(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinScaffold(
      title: 'Open link',
      body: LockinList(
        children: [
          LockinCard(
            padding: const EdgeInsets.fromLTRB(14, 14, 16, 14),
            child: Row(
              children: [
                Icon(Icons.link_rounded, size: 19, color: palette.faint),
                const SizedBox(width: LockinSpace.md),
                Expanded(
                  child: Text(
                    widget.url,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.body(palette)
                        .copyWith(color: palette.text.withValues(alpha: 0.88)),
                  ),
                ),
              ],
            ),
          ),
          const NoticeBanner(message: _noneReason),
        ],
      ),
    );
  }
}

class _BrowserRow extends StatelessWidget {
  const _BrowserRow({
    required this.browser,
    required this.selected,
    required this.onTap,
  });

  final LinkBrowserOption browser;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      onTap: onTap,
      selected: selected,
      padding: const EdgeInsets.all(14),
      child: Row(
        children: [
          IconBadge(
            icon: Icons.public_rounded,
            tone: selected ? LockinTone.accent : LockinTone.neutral,
            tinted: selected,
          ),
          const SizedBox(width: 14),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(browser.name, style: LockinType.title(palette)),
                const SizedBox(height: 2),
                Text(
                  browser.privateFromOtherApps
                      ? 'Private tabs work'
                      : 'Normal tabs only',
                  style: LockinType.body(palette),
                ),
              ],
            ),
          ),
          const SizedBox(width: 12),
          _Radio(selected: selected),
        ],
      ),
    );
  }
}

class _Radio extends StatelessWidget {
  const _Radio({required this.selected});

  final bool selected;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Container(
      width: 20,
      height: 20,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        color: selected ? palette.accent : null,
        border: selected ? null : Border.all(color: palette.faint, width: 1.5),
      ),
      child: selected
          ? Icon(Icons.check_rounded, size: 14, color: palette.onAccent)
          : null,
    );
  }
}
