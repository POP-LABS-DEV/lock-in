import 'dart:io' as io;

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';

void main() {
  test('Mac client finds the user daemon socket before the sandbox path', () {
    const home = '/Users/tester';
    const user = '$home/Library/Application Support/Lock-In/lockind.sock';
    const sandbox =
        '$home/Library/Application Support/Lock-In-dev/lockind.sock';
    const legacy =
        '$home/Library/Application Support/Lock-In-dev/state/lockind.sock';

    expect(
      MacDaemonClient.resolveSocketPath(
        environment: {'HOME': home},
        exists: (path) => path == user,
      ),
      user,
    );
    expect(
      MacDaemonClient.resolveSocketPath(
        environment: {'HOME': home},
        exists: (path) => path == sandbox,
      ),
      sandbox,
    );
    expect(
      MacDaemonClient.resolveSocketPath(
        environment: {'HOME': home},
        exists: (path) => path == legacy,
      ),
      legacy,
    );
    expect(
      MacDaemonClient.resolveSocketPath(
        environment: {'HOME': home},
        exists: (_) => false,
      ),
      user,
    );
    expect(
      MacDaemonClient.resolveSocketPath(
        environment: {'LOCKIN_SOCKET': '/tmp/custom.sock', 'HOME': home},
        exists: (_) => true,
      ),
      '/tmp/custom.sock',
    );
  });

  test('Linux daemon client uses the Mac socket on macOS', () {
    if (!io.Platform.isMacOS) return;
    expect(
      LinuxDaemonClient.resolveSocketPath(),
      MacDaemonClient.resolveSocketPath(),
    );
  });

  test('LOCKIN_SOCKET wins over every on-disk candidate', () {
    expect(
      MacDaemonClient.resolveSocketPathFor(
        envSocket: '/tmp/custom-lockind.sock',
        home: '/Users/tester',
        exists: (_) => true,
      ),
      '/tmp/custom-lockind.sock',
    );
  });

  test('user install socket beats the old Lock-In-dev path', () {
    const home = '/Users/tester';
    const user = '$home/Library/Application Support/Lock-In/lockind.sock';
    const dev =
        '$home/Library/Application Support/Lock-In-dev/state/lockind.sock';
    expect(
      MacDaemonClient.resolveSocketPathFor(
        envSocket: null,
        home: home,
        exists: (path) => path == user || path == dev,
      ),
      user,
    );
  });

  test('falls back to the user socket when nothing is present', () {
    expect(
      MacDaemonClient.resolveSocketPathFor(
        envSocket: '',
        home: '/Users/tester',
        exists: (_) => false,
      ),
      '/Users/tester/Library/Application Support/Lock-In/lockind.sock',
    );
  });
}
