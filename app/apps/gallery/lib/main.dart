import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'deck.dart';
import 'gallery_chrome.dart';

void main() {
  runApp(const GalleryApp());
}

class GalleryApp extends StatelessWidget {
  const GalleryApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'Lock-In gallery',
      debugShowCheckedModeBanner: false,
      theme: LockinTheme.dark(),
      home: const GalleryDeck(),
    );
  }
}

class GalleryDeck extends StatefulWidget {
  const GalleryDeck({super.key});

  @override
  State<GalleryDeck> createState() => _GalleryDeckState();
}

class _GalleryDeckState extends State<GalleryDeck> {
  static final _rules = _indexOf('rules');
  static final _buddy = _indexOf('buddy');
  static final _settings = _indexOf('settings');

  static int _indexOf(String golden) {
    return deckPages.indexWhere((page) => page.golden == golden);
  }

  int _index = 0;

  final List<DeckPage> _slides = deckPages;

  @override
  void initState() {
    super.initState();
    HardwareKeyboard.instance.addHandler(_onKey);
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_onKey);
    super.dispose();
  }

  bool _onKey(KeyEvent event) {
    if (event is! KeyDownEvent) return false;
    if (event.logicalKey == LogicalKeyboardKey.arrowRight) {
      _go(_index + 1);
      return true;
    }
    if (event.logicalKey == LogicalKeyboardKey.arrowLeft) {
      _go(_index - 1);
      return true;
    }
    return false;
  }

  void _go(int index) {
    final last = _slides.length - 1;
    final next = index < 0 ? 0 : (index > last ? last : index);
    setState(() => _index = next);
  }

  void _onTab(LockinTab tab) {
    _go(switch (tab) {
      LockinTab.rules => _rules,
      LockinTab.buddy => _buddy,
      LockinTab.settings => _settings,
    });
  }

  @override
  Widget build(BuildContext context) {
    final nav = GalleryNav(
      onTab: _onTab,
      onBack: _index == 0 ? null : () => _go(_index - 1),
    );
    final slide = _slides[_index];
    final labelStyle = LockinType.body(LockinPalette.dark);
    return CallbackShortcuts(
      bindings: {
        const SingleActivator(LogicalKeyboardKey.arrowRight): () =>
            _go(_index + 1),
        const SingleActivator(LogicalKeyboardKey.arrowLeft): () =>
            _go(_index - 1),
      },
      child: Focus(
        autofocus: true,
        child: ColoredBox(
          color: const Color(0xFF080809),
          child: Column(
            children: [
              Expanded(
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(24, 24, 24, 8),
                  child: PhoneStage(child: slide.build(nav)),
                ),
              ),
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
                child: Row(
                  children: [
                    IconButton(
                      onPressed: _index == 0 ? null : () => _go(_index - 1),
                      icon: const Icon(Icons.chevron_left),
                      color: LockinPalette.dark.text,
                    ),
                    Expanded(
                      child: Text(
                        '${slide.title}   ${_index + 1} / ${_slides.length}',
                        textAlign: TextAlign.center,
                        style: labelStyle,
                      ),
                    ),
                    IconButton(
                      onPressed: _index == _slides.length - 1
                          ? null
                          : () => _go(_index + 1),
                      icon: const Icon(Icons.chevron_right),
                      color: LockinPalette.dark.text,
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
