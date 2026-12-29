import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/classify_failure.dart';

void main() {
  tearDown(() {
    resetClassifyFailureForTest();
    classifyRetryDelay = const Duration(seconds: 5);
  });

  test('reportClassifyFailure emits and retries once after delay', () async {
    classifyRetryDelay = Duration.zero;
    final seen = <ClassifyFailure>[];
    final sub = classifyFailureEvents.stream.listen(seen.add);
    var retries = 0;

    reportClassifyFailure(
      appId: 'com.example.app',
      label: 'Example',
      retry: () => retries += 1,
    );

    expect(seen, hasLength(1));
    expect(seen.single.appId, 'com.example.app');
    expect(seen.single.message, contains('Retrying'));
    expect(retries, 0);

    await Future<void>.delayed(Duration.zero);
    expect(retries, 1);

    await sub.cancel();
  });
}
