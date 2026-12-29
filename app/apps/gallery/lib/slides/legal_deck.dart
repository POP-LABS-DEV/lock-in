import 'package:lockin_ui/lockin_ui.dart';

import '../deck_page.dart';

final legalDeck = <DeckPage>[
  DeckPage(
    'privacy_security',
    'Data & Relay Security',
    (nav) => PrivacySecurityScreen(
      relayStatusTitle: 'Key shares stay on this phone',
      relayStatusDetail:
          'Sync envelopes are end-to-end encrypted with your keys. Unlock key '
          'shares never leave this phone.',
      relayStatusBadge: 'Encrypted',
      deviceId: 'fln7vcwny5xcmfk3y5rao4geem',
      onOpenLegal: galleryNoop,
      onBack: nav.onBack,
    ),
    height: 1520,
    light: true,
  ),
  DeckPage(
    'legal_privacy_policy',
    'Legal: Privacy Policy',
    (nav) => LegalScreen(
      initialTab: LegalTab.privacy,
      appVersion: '2.0.0',
      onOpenSecurity: galleryNoop,
      onShowThirdPartyLicenses: galleryNoop,
      onBack: nav.onBack,
    ),
    height: 1360,
  ),
  DeckPage(
    'legal_terms',
    'Legal: Terms of Use',
    (nav) => LegalScreen(
      initialTab: LegalTab.terms,
      appVersion: '2.0.0',
      onBack: nav.onBack,
    ),
    height: 1200,
  ),
  DeckPage(
    'legal_licenses',
    'Legal: Licenses',
    (nav) => LegalScreen(
      initialTab: LegalTab.licenses,
      appVersion: '2.0.0',
      onShowThirdPartyLicenses: galleryNoop,
      onBack: nav.onBack,
    ),
    height: 1060,
  ),
];
