import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/enforcement_badges.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  final flow = Flow(
    id: 'web',
    selects: [SelectorRef(kind: 'host', key: 'example.com')],
  );
  final bundle = PolicyBundle();
  final connected = BrowserRegistrations(
    browsers: [
      BrowserRegistration(
        appId: 'org.mozilla.firefox',
        status: BrowserStatus.BROWSER_STATUS_CONNECTED,
      ),
    ],
  );

  test('missing capability report stays unavailable (fail closed)', () {
    final badges = computeEnforcementBadges(
      flow: flow,
      bundle: bundle,
      browserRegistrations: connected,
      permissions: null,
      browserCapabilities: null,
    );
    expect(badges.extension, EnforcementStatus.unavailable);
    expect(badges.extensionTooltip, contains('waiting for capability report'));
  });

  test('connected without DNR is fallback', () {
    final badges = computeEnforcementBadges(
      flow: flow,
      bundle: bundle,
      browserRegistrations: connected,
      permissions: null,
      browserCapabilities: {
        'org.mozilla.firefox': CapabilityReport(dnrSupported: false),
      },
    );
    expect(badges.extension, EnforcementStatus.fallback);
  });

  test('connected with DNR is available', () {
    final badges = computeEnforcementBadges(
      flow: flow,
      bundle: bundle,
      browserRegistrations: connected,
      permissions: null,
      browserCapabilities: {
        'org.mozilla.firefox': CapabilityReport(dnrSupported: true),
      },
    );
    expect(badges.extension, EnforcementStatus.available);
  });
}
