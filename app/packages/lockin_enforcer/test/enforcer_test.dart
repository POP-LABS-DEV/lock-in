import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

class _BlockEverything extends EnforcerApi {
  PolicyBundle? received;

  @override
  Future<Uint8List> evaluate(
    Uint8List bundle,
    Uint8List context,
    Uint8List event,
  ) async {
    received = PolicyBundle.fromBuffer(bundle);
    return Verdict(
      decision: Decision.DECISION_BLOCK,
      flowId: 'all',
      explanation: Explanation(headline: 'Everything is blocked.'),
    ).writeToBuffer();
  }
}

class _Store extends EnforcerApi {
  Uint8List? flowBytes;
  bool? remove;
  Uint8List? evaluated;
  Uint8List? writtenBundle;

  @override
  Future<void> writeBundle(Uint8List bundle) async {
    writtenBundle = bundle;
  }

  @override
  Future<Uint8List> applyFlow(Uint8List flow, bool remove) async {
    flowBytes = flow;
    this.remove = remove;
    final edited = Flow.fromBuffer(flow);
    return PolicyBundle(flows: remove ? const <Flow>[] : [edited])
        .writeToBuffer();
  }

  @override
  Future<Uint8List> evaluate(
    Uint8List bundle,
    Uint8List context,
    Uint8List event,
  ) async {
    evaluated = bundle;
    return Verdict(decision: Decision.DECISION_ALLOW).writeToBuffer();
  }
}

void main() {
  test('applyFlow returns the bundle the next evaluate reads', () async {
    final api = _Store();
    final flow = Flow(
      id: 'editor',
      enabled: true,
      summary: 'Instagram is blocked.',
    );

    final bundle = await Enforcer(api: api).applyFlow(flow);

    expect(Flow.fromBuffer(api.flowBytes!).summary, 'Instagram is blocked.');
    expect(api.remove, isFalse);
    expect(bundle.flows.single.id, 'editor');

    await Enforcer(api: api).evaluate(bundle, EvalContext(), Event());
    expect(PolicyBundle.fromBuffer(api.evaluated!).flows.single.id, 'editor');
  });

  test('writeBundle writes the bundle bytes to the api', () async {
    final api = _Store();
    final bundle = PolicyBundle(
      flows: [Flow(id: 'restored-flow', enabled: true)],
    );
    await Enforcer(api: api).writeBundle(bundle);
    expect(api.writtenBundle, isNotNull);
    final restored = PolicyBundle.fromBuffer(api.writtenBundle!);
    expect(restored.flows.single.id, 'restored-flow');
  });

  test('evaluate sends protobuf bytes and decodes the verdict', () async {
    final api = _BlockEverything();
    final bundle = PolicyBundle(flows: [Flow(id: 'all')]);

    final verdict = await Enforcer(api: api)
        .evaluate(bundle, EvalContext(), Event());

    expect(api.received?.flows.single.id, 'all');
    expect(verdict.decision, Decision.DECISION_BLOCK);
    expect(verdict.explanation.headline, 'Everything is blocked.');
  });

  test('applyWebConfig sends the web config', () async {
    final api = _WebStore();
    final config = WebConfig(
      readWebviewUrls: true,
      linkOpen: LinkOpen(
        browser: LinkBrowserChoice.LINK_BROWSER_CHOICE_FIXED,
        browserAppId: 'org.mozilla.firefox',
        privateBrowsing: LinkPrivateChoice.LINK_PRIVATE_CHOICE_ASK,
      ),
    );

    final bundle = await Enforcer(api: api).applyWebConfig(config);

    final sent = WebConfig.fromBuffer(api.config!);
    expect(sent.readWebviewUrls, isTrue);
    expect(sent.linkOpen.browser, LinkBrowserChoice.LINK_BROWSER_CHOICE_FIXED);
    expect(sent.linkOpen.browserAppId, 'org.mozilla.firefox');
    expect(
      sent.linkOpen.privateBrowsing,
      LinkPrivateChoice.LINK_PRIVATE_CHOICE_ASK,
    );
    expect(bundle.flows.single.id, 'web');
  });
}

class _WebStore extends EnforcerApi {
  Uint8List? config;

  @override
  Future<Uint8List> applyWebConfig(Uint8List config) async {
    this.config = config;
    return PolicyBundle(flows: [Flow(id: 'web')]).writeToBuffer();
  }
}
