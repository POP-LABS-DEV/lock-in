import 'package:flutter/material.dart';

import '../colors.dart';
import '../icon_badge.dart';
import '../type.dart';

/// Scrimmed modal sheet overlay with drag handle, header, scrollable body, and footer.
class LockinSheetFrame extends StatelessWidget {
  const LockinSheetFrame({
    super.key,
    required this.title,
    required this.child,
    this.subtitle,
    this.icon,
    this.iconTone = LockinTone.accent,
    this.footer,
    this.onDismiss,
  });

  final String title;
  final String? subtitle;
  final IconData? icon;
  final LockinTone iconTone;
  final Widget child;
  final Widget? footer;
  final VoidCallback? onDismiss;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final bottomInset = MediaQuery.paddingOf(context).bottom;
    final maxHeight = MediaQuery.sizeOf(context).height * 0.82;
    final iconData = icon;
    final subtitleText = subtitle;
    final footerWidget = footer;
    return Positioned.fill(
      child: Stack(
        children: [
          Positioned.fill(
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: onDismiss,
              child: ColoredBox(color: Colors.black.withValues(alpha: 0.62)),
            ),
          ),
          Align(
            alignment: Alignment.bottomCenter,
            child: ConstrainedBox(
              constraints: BoxConstraints(maxHeight: maxHeight),
              child: Material(
                color: palette.surface,
                shape: RoundedRectangleBorder(
                  borderRadius: const BorderRadius.vertical(
                    top: Radius.circular(24),
                  ),
                  side: BorderSide(color: palette.line),
                ),
                clipBehavior: Clip.antiAlias,
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Center(
                      child: Container(
                        width: 36,
                        height: 4,
                        margin: const EdgeInsets.only(top: 10, bottom: 8),
                        decoration: BoxDecoration(
                          color: palette.faint.withValues(alpha: 0.5),
                          borderRadius: BorderRadius.circular(
                            LockinRadius.pill,
                          ),
                        ),
                      ),
                    ),
                    Padding(
                      padding: const EdgeInsets.fromLTRB(20, 4, 12, 14),
                      child: Row(
                        children: [
                          if (iconData != null) ...[
                            IconBadge(
                              icon: iconData,
                              tone: iconTone,
                              tinted: true,
                              size: 40,
                            ),
                            const SizedBox(width: 12),
                          ],
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  title,
                                  style: LockinType.title(palette).copyWith(
                                    fontSize: 18,
                                    fontWeight: FontWeight.w700,
                                  ),
                                ),
                                if (subtitleText != null &&
                                    subtitleText.isNotEmpty) ...[
                                  const SizedBox(height: 2),
                                  Text(
                                    subtitleText,
                                    style: LockinType.small(palette),
                                  ),
                                ],
                              ],
                            ),
                          ),
                          if (onDismiss != null)
                            IconButton(
                              tooltip: 'Close',
                              onPressed: onDismiss,
                              icon: Icon(
                                Icons.close_rounded,
                                size: 20,
                                color: palette.muted,
                              ),
                              style: IconButton.styleFrom(
                                tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                                minimumSize: const Size(36, 36),
                                fixedSize: const Size(36, 36),
                              ),
                            ),
                        ],
                      ),
                    ),
                    Divider(color: palette.line, height: 1),
                    Flexible(
                      child: SingleChildScrollView(
                        padding: const EdgeInsets.fromLTRB(20, 16, 20, 16),
                        child: child,
                      ),
                    ),
                    if (footerWidget != null)
                      DecoratedBox(
                        decoration: BoxDecoration(
                          border: Border(top: BorderSide(color: palette.line)),
                        ),
                        child: Padding(
                          padding: EdgeInsets.fromLTRB(
                            20,
                            12,
                            20,
                            16 + bottomInset,
                          ),
                          child: footerWidget,
                        ),
                      )
                    else
                      SizedBox(height: bottomInset),
                  ],
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}
