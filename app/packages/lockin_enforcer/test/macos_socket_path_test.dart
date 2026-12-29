import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';

void main() {
  test('Mac daemon client prefers the user install socket', () {
    const home = '/Users/tester';
    const user = '$home/Library/Application Support/Lock-In/lockind.sock';
    const sandbox =
        '$home/Library/Application Support/Lock-In-dev/lockind.sock';
    const legacy =
        '$home/Library/Application Support/Lock-In-dev/state/lockind.sock';

    expect(
      MacDaemonClient.resolveSocketPath(
        environment: {'HOME': home},
        exists: (path) => path == user || path == sandbox || path == legacy,
      ),
      user,
    );
    expect(
      MacDaemonClient.resolveSocketPath(
        environment: {'HOME': home},
        exists: (_) => false,
      ),
      user,
    );
  });
}
