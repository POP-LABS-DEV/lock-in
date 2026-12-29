import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_switch.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'allowed_app.dart';
import 'target_icon.dart';

class AllowedAtNightScreen extends StatefulWidget {
  const AllowedAtNightScreen({
    super.key,
    this.always = const [],
    this.headphones = const [],
    this.intro = 'These stay open during Night. Everything else is blocked until 7:00 am.',
    this.closeOnDisconnect,
    this.disconnectTitle = 'Block on disconnect',
    this.disconnectSubtitle = 'Spotify closes when they drop',
    this.onBack,
    this.onAdd,
    this.onRemove,
    this.onCloseOnDisconnect,
  });

  final List<AllowedApp> always;
  final List<AllowedApp> headphones;
  final String intro;

  /// Null hides the disconnect row.
  final bool? closeOnDisconnect;
  final String disconnectTitle;
  final String disconnectSubtitle;
  final VoidCallback? onBack;
  final VoidCallback? onAdd;
  final ValueChanged<AllowedApp>? onRemove;
  final ValueChanged<bool>? onCloseOnDisconnect;

  @override
  State<AllowedAtNightScreen> createState() => _AllowedAtNightScreenState();
}

class _AllowedAtNightScreenState extends State<AllowedAtNightScreen> {
  late bool _closeOnDisconnect;

  @override
  void initState() {
    super.initState();
    _closeOnDisconnect = widget.closeOnDisconnect ?? false;
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final remove = widget.onRemove;
    return LockinScaffold(
      title: 'Allowed at night',
      onBack: widget.onBack,
      body: LockinList(
        children: [
          Text(widget.intro, style: LockinType.body(palette)),
          SectionLabel(
            text: 'Always',
            trailing: '${widget.always.length} apps',
          ),
          if (widget.always.isEmpty)
            LockinCard(
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 18),
              child: Text(
                'Nothing is allowed yet.',
                style: LockinType.body(palette),
              ),
            )
          else
            LockinGroup(
              children: [
                for (final app in widget.always)
                  _allowedRow(
                    palette: palette,
                    app: app,
                    trailing: remove == null ? app.tag : 'Remove',
                    danger: remove != null,
                    onTap: remove == null ? null : () => remove(app),
                  ),
              ],
            ),
          SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: 'Add app',
              icon: Icons.add,
              kind: LockinButtonKind.secondary,
              onPressed: widget.onAdd ?? () {},
            ),
          ),
          if (widget.headphones.isNotEmpty) ...[
            SectionLabel(
              text: 'Only with these headphones',
              trailing: '${widget.headphones.length}',
            ),
            LockinGroup(
              children: [
                for (final app in widget.headphones)
                  _allowedRow(palette: palette, app: app, trailing: app.tag),
              ],
            ),
          ],
          if (widget.closeOnDisconnect != null)
            LockinGroup(
              children: [
                GroupRow(
                  icon: Icons.bluetooth_disabled_rounded,
                  title: widget.disconnectTitle,
                  subtitle: widget.disconnectSubtitle,
                  trailing: LockinSwitch(
                    value: _closeOnDisconnect,
                    onChanged: (value) {
                      setState(() => _closeOnDisconnect = value);
                      widget.onCloseOnDisconnect?.call(value);
                    },
                  ),
                ),
              ],
            ),
        ],
      ),
    );
  }

  Widget _allowedRow({
    required LockinPalette palette,
    required AllowedApp app,
    String? trailing,
    bool danger = false,
    VoidCallback? onTap,
  }) {
    final badge = trailing;
    return InkWell(
      onTap: onTap,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
        child: Row(
          children: [
            TargetIcon(
              name: app.name,
              image: app.image,
              icon: app.icon,
              size: 36,
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    app.name,
                    style: LockinType.title(palette).copyWith(fontSize: 15),
                  ),
                  if (app.reason.isNotEmpty) ...[
                    const SizedBox(height: 2),
                    Text(app.reason, style: LockinType.small(palette)),
                  ],
                ],
              ),
            ),
            if (badge != null && badge.isNotEmpty) ...[
              const SizedBox(width: 8),
              ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 120),
                child: LockinPill(
                  label: badge,
                  tone: danger ? LockinTone.danger : LockinTone.neutral,
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}
