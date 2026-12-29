import 'dart:typed_data';

import 'package:flutter/material.dart';

import 'colors.dart';
import 'lockin_pill.dart';
import 'type.dart';

/// Turns on the sync/refresh control next to Extensions for the nearest [LockinHeader].
/// The PC rules screen always provides this. The phone provides it once another device is paired.
class LockinSyncButton extends InheritedWidget {
  const LockinSyncButton({
    super.key,
    required this.onPressed,
    this.syncing = false,
    this.tooltip = 'Sync state & rules',
    required super.child,
  });

  final VoidCallback onPressed;
  final bool syncing;
  final String tooltip;

  static LockinSyncButton? maybeOf(BuildContext context) {
    return context.dependOnInheritedWidgetOfExactType<LockinSyncButton>();
  }

  @override
  bool updateShouldNotify(LockinSyncButton oldWidget) {
    return onPressed != oldWidget.onPressed ||
        syncing != oldWidget.syncing ||
        tooltip != oldWidget.tooltip;
  }
}

/// Turns on the puzzle control for the nearest [LockinHeader].
/// Screens that do not wrap this leave the header unchanged.
class LockinExtensionsButton extends InheritedWidget {
  const LockinExtensionsButton({
    super.key,
    required this.onPressed,
    required super.child,
  });

  final VoidCallback onPressed;

  static LockinExtensionsButton? maybeOf(BuildContext context) {
    return context.dependOnInheritedWidgetOfExactType<LockinExtensionsButton>();
  }

  @override
  bool updateShouldNotify(LockinExtensionsButton oldWidget) {
    return onPressed != oldWidget.onPressed;
  }
}

/// Tap and identity data for the header's person mark. Rules, Buddy, and Settings use this for Account.
class LockinAvatarAction extends InheritedWidget {
  const LockinAvatarAction({
    super.key,
    required this.onAvatar,
    this.avatarLabel,
    this.avatarBytes,
    required super.child,
  });

  final VoidCallback onAvatar;
  final String? avatarLabel;
  final Uint8List? avatarBytes;

  static LockinAvatarAction? maybeOf(BuildContext context) {
    return context.dependOnInheritedWidgetOfExactType<LockinAvatarAction>();
  }

  @override
  bool updateShouldNotify(LockinAvatarAction oldWidget) {
    return onAvatar != oldWidget.onAvatar ||
        avatarLabel != oldWidget.avatarLabel ||
        avatarBytes != oldWidget.avatarBytes;
  }
}

class LockinHeader extends StatelessWidget {
  const LockinHeader({
    super.key,
    required this.title,
    this.onBack,
    this.pill,
    this.avatarLabel,
    this.avatarBytes,
    this.showAvatar = true,
    this.onAvatar,
  });

  final String title;
  final VoidCallback? onBack;
  final String? pill;
  final String? avatarLabel;
  final Uint8List? avatarBytes;
  final bool showAvatar;
  final VoidCallback? onAvatar;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final pillLabel = pill;
    final inheritedAvatar = LockinAvatarAction.maybeOf(context);
    final initial = avatarLabel ?? inheritedAvatar?.avatarLabel;
    final photo = avatarBytes ?? inheritedAvatar?.avatarBytes;
    final hasPhoto = photo != null && photo.isNotEmpty;
    final sync = LockinSyncButton.maybeOf(context);
    final extensions = LockinExtensionsButton.maybeOf(context);
    final avatarTap = onAvatar ?? inheritedAvatar?.onAvatar;
    final mark = Container(
      width: 36,
      height: 36,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: palette.surfaceHigh,
        shape: BoxShape.circle,
        border: Border.all(color: palette.line),
      ),
      child: hasPhoto
          ? ClipOval(
              child: Image.memory(
                photo,
                width: 34,
                height: 34,
                fit: BoxFit.cover,
                gaplessPlayback: true,
              ),
            )
          : (initial == null || initial.isEmpty)
          ? Icon(Icons.person_outline_rounded, size: 19, color: palette.muted)
          : Text(
              initial,
              style: LockinType.title(palette)
                  .copyWith(color: palette.accent, fontSize: 15),
            ),
    );
    return Padding(
      padding: EdgeInsets.fromLTRB(onBack == null ? 20 : 8, 16, 20, 12),
      child: Row(
        children: [
          if (onBack != null) ...[
            IconButton(
              onPressed: onBack,
              icon: const Icon(Icons.arrow_back_rounded, size: 22),
              color: palette.text,
            ),
            const SizedBox(width: 2),
          ],
          Expanded(
            child: Text(
              title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: LockinType.screenTitle(palette),
            ),
          ),
          if (pillLabel != null) ...[
            const SizedBox(width: 8),
            LockinPill(label: pillLabel, tone: LockinTone.accent, dot: true),
          ],
          if (sync != null) ...[
            const SizedBox(width: 8),
            IconButton(
              tooltip: sync.tooltip,
              onPressed: sync.syncing ? null : sync.onPressed,
              color: palette.text,
              style: IconButton.styleFrom(
                tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                minimumSize: const Size(36, 36),
                fixedSize: const Size(36, 36),
                padding: EdgeInsets.zero,
                visualDensity: VisualDensity.compact,
              ),
              icon: sync.syncing
                  ? SizedBox(
                      width: 18,
                      height: 18,
                      child: CircularProgressIndicator(
                        strokeWidth: 2,
                        color: palette.accent,
                      ),
                    )
                  : const Icon(Icons.refresh_rounded, size: 22),
            ),
          ],
          if (extensions != null) ...[
            SizedBox(width: sync == null ? 8 : 4),
            IconButton(
              tooltip: 'Extensions',
              onPressed: extensions.onPressed,
              color: palette.text,
              style: IconButton.styleFrom(
                tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                minimumSize: const Size(36, 36),
                fixedSize: const Size(36, 36),
                padding: EdgeInsets.zero,
                visualDensity: VisualDensity.compact,
              ),
              icon: const Icon(Icons.extension_outlined, size: 22),
            ),
          ],
          if (showAvatar) ...[
            SizedBox(width: extensions == null && sync == null ? 10 : 8),
            if (avatarTap == null)
              mark
            else
              Tooltip(
                message: 'Account',
                child: GestureDetector(
                  onTap: avatarTap,
                  behavior: HitTestBehavior.opaque,
                  child: mark,
                ),
              ),
          ],
        ],
      ),
    );
  }
}
