import 'dart:typed_data';

import 'package:flutter/material.dart';

import 'colors.dart';
import 'lockin_checkbox.dart';
import 'lockin_pill.dart';
import 'lockin_search_field.dart';
import 'pages/rules/target_icon.dart';
import 'type.dart';

class PickedApp {
  const PickedApp({
    required this.packageName,
    required this.label,
    this.icon,
    this.image,
    this.badge,
  });

  final String packageName;
  final String label;
  final IconData? icon;
  final Uint8List? image;
  final String? badge;
}

class AppPicker extends StatefulWidget {
  const AppPicker({
    super.key,
    required this.apps,
    this.selected = const {},
    this.onToggle,
    this.trailing,
    this.maxHeight = 360,
    this.emptyLabel = 'No app matches that.',
  });

  final List<PickedApp> apps;
  final Set<String> selected;
  final ValueChanged<PickedApp>? onToggle;
  final Widget Function(PickedApp app)? trailing;
  final double maxHeight;
  final String emptyLabel;

  @override
  State<AppPicker> createState() => _AppPickerState();
}

class _AppPickerState extends State<AppPicker> {
  String _query = '';

  List<PickedApp> get _shown {
    final query = _query.trim().toLowerCase();
    if (query.isEmpty) return widget.apps;
    return [
      for (final app in widget.apps)
        if (app.label.toLowerCase().contains(query) ||
            app.packageName.toLowerCase().contains(query) ||
            (app.badge?.toLowerCase().contains(query) ?? false))
          app,
    ];
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final shown = _shown;
    final toggle = widget.onToggle;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        LockinSearchField(
          hint: 'Search apps',
          onChanged: (value) => setState(() => _query = value),
        ),
        const SizedBox(height: 10),
        Container(
          constraints: BoxConstraints(maxHeight: widget.maxHeight),
          decoration: BoxDecoration(
            color: palette.surface,
            borderRadius: BorderRadius.circular(18),
            border: Border.all(color: palette.line),
          ),
          clipBehavior: Clip.antiAlias,
          child: shown.isEmpty
              ? Padding(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 18,
                    vertical: 22,
                  ),
                  child: Row(
                    children: [
                      Icon(Icons.apps_rounded, size: 18, color: palette.faint),
                      const SizedBox(width: 10),
                      Expanded(
                        child: Text(
                          widget.emptyLabel,
                          style: LockinType.small(palette),
                        ),
                      ),
                    ],
                  ),
                )
              : ListView.separated(
                  primary: false,
                  shrinkWrap: true,
                  padding: EdgeInsets.zero,
                  itemCount: shown.length,
                  separatorBuilder: (_, _) =>
                      Divider(height: 1, indent: 68, color: palette.line),
                  itemBuilder: (context, index) {
                    final app = shown[index];
                    final picked = widget.selected.contains(app.packageName);
                    return _PickerRow(
                      app: app,
                      selected: picked,
                      showCheck: toggle != null && widget.trailing == null,
                      trailing: widget.trailing?.call(app),
                      onTap: toggle == null ? null : () => toggle(app),
                    );
                  },
                ),
        ),
      ],
    );
  }
}

class _PickerRow extends StatelessWidget {
  const _PickerRow({
    required this.app,
    required this.selected,
    required this.showCheck,
    this.trailing,
    this.onTap,
  });

  final PickedApp app;
  final bool selected;
  final bool showCheck;
  final Widget? trailing;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final end = trailing;
    return Material(
      color: selected
          ? palette.accent.withValues(alpha: 0.08)
          : Colors.transparent,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 11),
          child: Row(
            children: [
              TargetIcon(
                name: app.label,
                image: app.image,
                icon: app.icon ?? Icons.apps_outlined,
                selected: selected,
                size: 40,
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      app.label,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.body(palette).copyWith(
                        fontWeight: selected
                            ? FontWeight.w700
                            : FontWeight.w600,
                      ),
                    ),
                    const SizedBox(height: 1),
                    Text(
                      app.packageName,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.small(palette)
                          .copyWith(fontSize: 12, color: palette.faint),
                    ),
                  ],
                ),
              ),
              if (app.badge != null && app.badge!.isNotEmpty) ...[
                const SizedBox(width: 8),
                ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 112),
                  child: LockinPill(label: app.badge!, tone: LockinTone.info),
                ),
              ],
              if (end != null) ...[const SizedBox(width: 8), end],
              if (showCheck) ...[
                const SizedBox(width: 10),
                LockinCheckbox(checked: selected),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
