import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lockin/network/grant.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/router.dart';
import 'package:lockin/network/upstreams_page.dart';

void main() {
  testWidgets('leaveForGrant navigates to grant route', (tester) async {
    final router = lockinRouter();
    addTearDown(router.dispose);
    await tester.pumpWidget(
      ProviderScope(child: MaterialApp.router(routerConfig: router)),
    );
    await tester.pump();

    // Navigate to a page first
    router.go('/network/upstreams');
    await tester.pumpAndSettle();

    // Call leaveForGrant directly using a context from within the router
    final context = tester.element(find.byType(UpstreamsPage));
    final result = const EditResult.missingGrant('UPSTREAM_CHANGE');
    leaveForGrant(context, result);
    await tester.pumpAndSettle();

    expect(find.text('Allow an upstream change.'), findsWidgets);
  });
}
