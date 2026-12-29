import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

class GalleryNav {
  const GalleryNav({required this.onTab, this.onBack});

  final ValueChanged<LockinTab> onTab;
  final VoidCallback? onBack;
}

class SlideList extends StatelessWidget {
  const SlideList({super.key, required this.children});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) => LockinList(children: children);
}

class PhoneStage extends StatelessWidget {
  const PhoneStage({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    return FittedBox(
      child: DecoratedBox(
        decoration: BoxDecoration(
          borderRadius: BorderRadius.circular(32),
          border: Border.all(color: LockinPalette.dark.line),
        ),
        child: ClipRRect(
          borderRadius: BorderRadius.circular(32),
          child: SizedBox(width: 390, height: 844, child: child),
        ),
      ),
    );
  }
}
