import 'dart:typed_data';

import 'package:flutter/material.dart';

import 'colors.dart';
import 'lockin_card.dart';
import 'lockin_pill.dart';
import 'type.dart';

class PersonRow extends StatelessWidget {
  const PersonRow({
    super.key,
    required this.initial,
    required this.name,
    required this.status,
    this.trailing,
    this.avatarBytes,
    this.onAvatarTap,
    this.onTap,
  });

  final String initial;
  final String name;
  final String status;
  final String? trailing;
  final Uint8List? avatarBytes;
  final VoidCallback? onAvatarTap;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final trailingLabel = trailing;
    final photo = avatarBytes;
    final hasPhoto = photo != null && photo.isNotEmpty;
    Widget avatar = Container(
      width: 44,
      height: 44,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: palette.accent.withValues(alpha: 0.16),
        shape: BoxShape.circle,
        border: hasPhoto ? Border.all(color: palette.line) : null,
      ),
      child: hasPhoto
          ? ClipOval(
              child: Image.memory(
                photo,
                width: 44,
                height: 44,
                fit: BoxFit.cover,
                gaplessPlayback: true,
              ),
            )
          : Text(
              initial,
              style: LockinType.title(palette).copyWith(
                color: palette.accent,
                fontSize: 17,
                fontWeight: FontWeight.w700,
              ),
            ),
    );
    if (onAvatarTap != null) {
      avatar = GestureDetector(
        onTap: onAvatarTap,
        behavior: HitTestBehavior.opaque,
        child: avatar,
      );
    }
    final card = LockinCard(
      padding: const EdgeInsets.all(14),
      child: Row(
        children: [
          avatar,
          const SizedBox(width: 14),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(name, style: LockinType.title(palette)),
                const SizedBox(height: 2),
                Text(status, style: LockinType.body(palette)),
              ],
            ),
          ),
          if (trailingLabel != null) ...[
            const SizedBox(width: 8),
            LockinPill(label: trailingLabel, tone: LockinTone.ok, dot: true),
          ],
        ],
      ),
    );
    if (onTap == null) return card;
    return GestureDetector(
      onTap: onTap,
      behavior: HitTestBehavior.opaque,
      child: card,
    );
  }
}
