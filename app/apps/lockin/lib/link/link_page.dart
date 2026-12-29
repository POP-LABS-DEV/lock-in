import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/host_events.dart';
import '../data/providers.dart';
import 'browser_offer.dart';

/// Reads the pending link and offers the browsers that can open it.
class LinkOpenPage extends ConsumerStatefulWidget {
  const LinkOpenPage({super.key, this.standalone = false});

  /// True when hosted in [LinkChooserActivity]: never opens Lock-In home,
  /// closes the chooser task immediately after opening or dismissing.
  final bool standalone;

  @override
  ConsumerState<LinkOpenPage> createState() => _LinkOpenPageState();
}

class _LinkOpenPageState extends ConsumerState<LinkOpenPage> {
  StreamSubscription<Uint8List>? _links;
  PendingLink? _pending;
  List<LinkBrowserOption> _browsers = const [];
  var _ready = false;

  @override
  void initState() {
    super.initState();
    _links = linkEvents.stream.listen((_) {
      unawaited(_load());
    });
    unawaited(_load());
  }

  @override
  void dispose() {
    unawaited(_links?.cancel());
    super.dispose();
  }

  Future<void> _load() async {
    final bytes = await ref.read(linkRepoProvider).pending();
    final pending = decodePendingLink(bytes);
    if (!mounted) return;
    if (pending.url.isEmpty) {
      setState(() {
        _pending = null;
        _ready = false;
      });
      _leave();
      return;
    }
    final installed = await ref.read(deviceRepoProvider).installedApps();
    final browsers = await offeredBrowsers(
      allowed: pending.allowedAppIds,
      installed: installed,
    );
    if (!mounted) return;
    setState(() {
      _pending = pending;
      _browsers = browsers;
      _ready = true;
    });
  }

  void _leave() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      if (widget.standalone) {
        unawaited(SystemNavigator.pop());
        return;
      }
      if (context.canPop()) {
        context.pop();
      } else {
        context.go('/');
      }
    });
  }

  Future<void> _open(LinkBrowserOption browser, bool private) async {
    final pending = _pending;
    if (pending == null || pending.url.isEmpty) return;
    await ref
        .read(linkRepoProvider)
        .open(browser.appId, pending.url, privateTab: private);
    if (widget.standalone) {
      await SystemNavigator.pop();
    }
  }

  @override
  Widget build(BuildContext context) {
    final pending = _pending;
    if (!_ready || pending == null || pending.url.isEmpty) {
      return const SizedBox.shrink();
    }
    final privateOn =
        pending.privateChoice == LinkPrivateChoice.LINK_PRIVATE_CHOICE_ON;
    return LinkOpenScreen(
      url: pending.url,
      browsers: _browsers,
      initialPrivate: privateOn,
      onOpen: (browser, private) => unawaited(_open(browser, private)),
    );
  }
}

PendingLink decodePendingLink(Uint8List bytes) {
  if (bytes.isEmpty) return PendingLink();
  return PendingLink.fromBuffer(bytes);
}
