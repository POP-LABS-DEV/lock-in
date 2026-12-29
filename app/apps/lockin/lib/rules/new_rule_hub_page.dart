import 'dart:async';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import 'decode.dart';
import 'v2_catalog.dart';

/// Live `/rules/new` Creation Hub hosting Basic Rule, Advanced Flow,
/// Draft From a Sentence, and installed-extension Templates.
class NewRuleHubPage extends ConsumerStatefulWidget {
  const NewRuleHubPage({super.key});

  @override
  ConsumerState<NewRuleHubPage> createState() => _NewRuleHubPageState();
}

class _NewRuleHubPageState extends ConsumerState<NewRuleHubPage> {
  PolicyBundle _bundle = PolicyBundle();

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final bytes = await ref.read(policyRepoProvider).readBundle();
      if (!mounted) return;
      setState(() => _bundle = decodeBundle(bytes));
    } catch (_) {}
  }

  Future<void> _openRoute(String path, {Object? extra}) async {
    await context.push(path, extra: extra);
    if (mounted && context.canPop()) {
      context.pop();
    }
  }

  @override
  Widget build(BuildContext context) {
    return NewRuleHubScreen(
      templates: templatesForBundle(_bundle),
      installedExtensionIds: installedExtensionIdsFor(_bundle),
      onBack: () => context.pop(),
      onCreateBasic: () => unawaited(_openRoute('/edit?mode=basic')),
      onCreateFlow: () => unawaited(_openRoute('/edit?mode=flow')),
      onDraftFromSentence: () => unawaited(_openRoute('/rules/draft')),
      onSelectTemplate: (template) {
        if (template.mode == RuleTemplateMode.flow &&
            template.flowSeed != null) {
          unawaited(_openRoute('/edit?mode=flow', extra: template.flowSeed));
        } else if (template.basicSeed != null) {
          unawaited(_openRoute('/edit?mode=basic', extra: template.basicSeed));
        } else {
          unawaited(_openRoute('/edit?mode=basic'));
        }
      },
    );
  }
}
