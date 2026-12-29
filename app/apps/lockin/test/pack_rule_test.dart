import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/pack_options.dart';
import 'package:lockin/rules/save_flow.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('an installed list stays on the rule and is one block chip', () {
    const draft = RuleDraft(
      targets: [
        RuleTarget(
          name: 'Ads',
          package: 'ads',
          kind: 'list',
          extensionId: 'lock-in.extension.list.ads',
        ),
      ],
    );
    final flow = flowFromDraft(draft);
    expect(flow.selects.single.extensionId, 'lock-in.extension.list.ads');
    expect(flow.selects.single.kind, 'list');
    expect(flow.selects.single.key, 'ads');

    final fields = packFieldsFor(
      PolicyBundle(
        extensions: [
          InstalledExtension(
            enabled: true,
            manifest: ExtensionManifest(
              id: 'lock-in.extension.list.ads',
              displayName: 'Ads',
              extensionClass: ExtensionClass.EXTENSION_CLASS_SITE_LIST,
            ),
          ),
          InstalledExtension(
            enabled: true,
            manifest: ExtensionManifest(
              id: 'lock-in.extension.list.media',
              displayName: 'FMHY',
              extensionClass: ExtensionClass.EXTENSION_CLASS_FREE_MEDIA,
            ),
          ),
        ],
      ),
    );
    expect(fields, hasLength(2));
    expect(fields.every((field) => field.title == 'Block site list'), isTrue);
    expect(fields.map((field) => field.choices.single.key), ['ads', 'media']);
  });

  test('the screen section is gated on an installed adult screen variant', () {
    expect(adultScreenVariant(PolicyBundle()), isNull);

    final installed = PolicyBundle(
      extensions: [
        InstalledExtension(
          enabled: true,
          manifest: ExtensionManifest(id: adultScreenExtensionId),
          config: AdultScreenInstall(variant: 'fp16').writeToBuffer(),
        ),
      ],
    );
    expect(adultScreenVariant(installed), 'fp16');
    final legacy = installed.deepCopy()
      ..extensions.first.config = AdultScreenInstall(variant: 'int8')
          .writeToBuffer();
    expect(adultScreenVariant(legacy), 'fp16');

    final off = installed.deepCopy()..extensions.first.enabled = false;
    expect(adultScreenVariant(off), isNull);

    final wrong = installed.deepCopy()
      ..extensions.first.config = AdultScreenInstall(variant: 'fp8')
          .writeToBuffer();
    expect(adultScreenVariant(wrong), isNull);

    final zero = flowFromDraft(
      const RuleDraft(screenWatch: true, falconsLine: 0, fiveClassLine: 1),
    );
    expect(zero.falconsLine, 0);
    expect(zero.fiveClassLine, 1);
    final shown = draftFromFlow(Flow(screenWatch: true));
    expect(shown.falconsLine, isNull);
    expect(shown.fiveClassLine, isNull);
    expect(
      flowFromDraft(const RuleDraft(falconsLine: 0.2)).hasFalconsLine(),
      isFalse,
    );
  });

  test('blockAtDns round-trips and unset means on', () {
    final off = flowFromDraft(
      const RuleDraft(
        targets: [
          RuleTarget(name: 'YouTube', package: 'youtube.com', kind: 'host'),
        ],
        blockAtDns: false,
      ),
    );
    expect(off.hasBlockAtDns(), isTrue);
    expect(off.blockAtDns, isFalse);
    expect(draftFromFlow(off).blockAtDns, isFalse);

    final on = flowFromDraft(
      const RuleDraft(
        targets: [
          RuleTarget(name: 'YouTube', package: 'youtube.com', kind: 'host'),
        ],
      ),
    );
    expect(on.blockAtDns, isTrue);
    expect(draftFromFlow(Flow()).blockAtDns, isTrue);
  });
}
