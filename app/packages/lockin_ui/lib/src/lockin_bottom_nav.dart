import 'package:flutter/material.dart';

import 'colors.dart';

enum LockinTab {
  rules(Icons.shield_outlined, Icons.shield, 'Rules'),
  buddy(Icons.handshake_outlined, Icons.handshake, 'Buddy'),
  settings(Icons.tune, Icons.tune, 'Settings');

  const LockinTab(this.icon, this.selectedIcon, this.label);

  final IconData icon;
  final IconData selectedIcon;
  final String label;
}

class LockinBottomNav extends StatelessWidget {
  const LockinBottomNav({super.key, required this.selected, this.onSelected});

  final LockinTab selected;
  final ValueChanged<LockinTab>? onSelected;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return DecoratedBox(
      decoration: BoxDecoration(
        color: palette.surface,
        border: Border(top: BorderSide(color: palette.line)),
      ),
      child: Padding(
        padding: EdgeInsets.only(
          top: 8,
          bottom: 14 + MediaQuery.paddingOf(context).bottom,
        ),
        child: Row(
          children: [
            for (final tab in LockinTab.values)
              Expanded(
                child: _NavItem(
                  tab: tab,
                  selected: tab == selected,
                  onTap: onSelected == null ? null : () => onSelected!(tab),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

class _NavItem extends StatelessWidget {
  const _NavItem({required this.tab, required this.selected, this.onTap});

  final LockinTab tab;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return InkWell(
      onTap: onTap,
      borderRadius: BorderRadius.circular(LockinRadius.control),
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 4),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Container(
              width: 60,
              height: 32,
              alignment: Alignment.center,
              decoration: BoxDecoration(
                color: selected ? palette.accent.withValues(alpha: 0.16) : null,
                borderRadius: BorderRadius.circular(LockinRadius.pill),
              ),
              child: Icon(
                selected ? tab.selectedIcon : tab.icon,
                size: 22,
                color: selected ? palette.accent : palette.faint,
              ),
            ),
            const SizedBox(height: 4),
            Text(
              tab.label,
              style: TextStyle(
                color: selected ? palette.text : palette.faint,
                fontSize: 12,
                fontWeight: selected ? FontWeight.w600 : FontWeight.w500,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
