import 'package:dashboard/main.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  testWidgets('dashboard home prompts sign-in', (tester) async {
    await tester.pumpWidget(const DashboardApp());
    await tester.pumpAndSettle();

    expect(find.text('Sign in to see your Lock-In summary'), findsOneWidget);
  });
}
