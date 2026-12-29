import 'dart:typed_data';

import 'package:flutter/material.dart';

import 'colors.dart';
import 'lockin_bottom_nav.dart';
import 'lockin_header.dart';

class LockinScaffold extends StatelessWidget {
  const LockinScaffold({
    super.key,
    required this.title,
    required this.body,
    this.onBack,
    this.pill,
    this.avatarLabel,
    this.avatarBytes,
    this.onAvatar,
    this.showAvatar = false,
    this.tab,
    this.onTab,
    this.footer,
  });

  final String title;
  final Widget body;
  final VoidCallback? onBack;
  final String? pill;
  final String? avatarLabel;
  final Uint8List? avatarBytes;
  final VoidCallback? onAvatar;
  final bool showAvatar;
  final LockinTab? tab;
  final ValueChanged<LockinTab>? onTab;

  /// Pinned under the body, above the tab bar. Usually the screen's main button.
  final Widget? footer;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final current = tab;
    final pinned = footer;
    final keyboardInset = MediaQuery.viewInsetsOf(context).bottom;
    final hideFooterForKeyboard = pinned != null && keyboardInset > 0;
    final isWide = MediaQuery.sizeOf(context).width >= 840;
    final bottomInset = (current == null || isWide)
        ? MediaQuery.paddingOf(context).bottom
        : 0.0;

    Widget content = Column(
      children: [
        SafeArea(
          bottom: false,
          child: LockinHeader(
            title: title,
            onBack: onBack,
            pill: pill,
            avatarLabel: avatarLabel,
            avatarBytes: avatarBytes,
            onAvatar: onAvatar,
            showAvatar:
                showAvatar ||
                current != null ||
                avatarLabel != null ||
                (avatarBytes != null && avatarBytes!.isNotEmpty),
          ),
        ),
        Expanded(
          child: MediaQuery.removePadding(
            context: context,
            removeTop: true,
            removeBottom:
                (pinned != null && !hideFooterForKeyboard) ||
                (current != null && !isWide),
            child: Padding(
              padding: EdgeInsets.only(
                bottom: hideFooterForKeyboard ? keyboardInset : 0,
              ),
              child: isWide
                  ? Align(
                      alignment: Alignment.topCenter,
                      child: ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 880),
                        child: body,
                      ),
                    )
                  : body,
            ),
          ),
        ),
        if (pinned != null && !hideFooterForKeyboard)
          DecoratedBox(
            decoration: BoxDecoration(
              color: palette.background,
              border: Border(top: BorderSide(color: palette.line)),
            ),
            child: Padding(
              padding: EdgeInsets.fromLTRB(20, 12, 20, 16 + bottomInset),
              child: isWide
                  ? Align(
                      alignment: Alignment.center,
                      child: ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 880),
                        child: pinned,
                      ),
                    )
                  : pinned,
            ),
          ),
        if (current != null && !isWide)
          LockinBottomNav(selected: current, onSelected: onTab),
      ],
    );

    if (current != null && isWide) {
      content = Row(
        children: [
          DecoratedBox(
            decoration: BoxDecoration(
              color: palette.surface,
              border: Border(right: BorderSide(color: palette.line)),
            ),
            child: NavigationRail(
              backgroundColor: palette.surface,
              selectedIndex: LockinTab.values.indexOf(current),
              onDestinationSelected: onTab == null
                  ? null
                  : (index) => onTab!(LockinTab.values[index]),
              labelType: NavigationRailLabelType.all,
              indicatorColor: palette.accent.withValues(alpha: 0.16),
              selectedIconTheme: IconThemeData(color: palette.accent),
              unselectedIconTheme: IconThemeData(color: palette.faint),
              selectedLabelTextStyle: TextStyle(
                color: palette.text,
                fontSize: 12,
                fontWeight: FontWeight.w600,
                fontFamily: 'Roboto',
              ),
              unselectedLabelTextStyle: TextStyle(
                color: palette.faint,
                fontSize: 12,
                fontWeight: FontWeight.w500,
                fontFamily: 'Roboto',
              ),
              destinations: [
                for (final item in LockinTab.values)
                  NavigationRailDestination(
                    icon: Icon(item.icon),
                    selectedIcon: Icon(item.selectedIcon),
                    label: Text(item.label),
                  ),
              ],
            ),
          ),
          Expanded(child: content),
        ],
      );
    }

    return Material(color: palette.background, child: content);
  }
}
