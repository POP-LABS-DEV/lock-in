import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'settings_page.dart';

const _lockinAppVersion = '2.0.0';

class LegalPage extends StatelessWidget {
  const LegalPage({super.key, this.initialTab = LegalTab.privacy});

  final LegalTab initialTab;

  static LegalTab tabFromQuery(String? value) {
    return switch (value?.toLowerCase()) {
      'terms' => LegalTab.terms,
      'licenses' => LegalTab.licenses,
      _ => LegalTab.privacy,
    };
  }

  @override
  Widget build(BuildContext context) {
    return LegalScreen(
      initialTab: initialTab,
      appVersion: _lockinAppVersion,
      onOpenSecurity: () => context.push('/settings/privacy-security'),
      onShowThirdPartyLicenses: () => showLicensePage(
        context: context,
        applicationName: 'Lock-In',
        applicationVersion: _lockinAppVersion,
        applicationLegalese:
            'GNU Affero General Public License v3.0 (AGPL-3.0)',
      ),
      onBack: () => settingsBack(context),
    );
  }
}
