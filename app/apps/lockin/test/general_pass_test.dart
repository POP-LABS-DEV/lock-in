import 'fakes/repo_fakes.dart';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/buddy/general_pass_service.dart';

void main() {
  const testNowMs = 1700000000000;

  group('GeneralPassService', () {
    test('requests daytime app pass via typed friction sentence', () async {
      final engine = FakeGeneralPassEngine(nowMs: testNowMs);
      final service = GeneralPassService(engine);

      final lease = await service.requestPass(
        packageName: 'com.work.chat',
        typedFriction: 'I understand this is a temporary 15 minute exception',
        minutes: 15,
        reason: 'Client call',
      );

      expect(lease.grantId, 'general-pass-1');
      expect(lease.planId, 'com.work.chat');
      expect(lease.startsAtUnixMs, Int64(testNowMs));
      expect(lease.endsAtUnixMs, Int64(testNowMs + 15 * 60 * 1000));
      expect(lease.grantedMinutes, 15);
      expect(lease.reason, 'Client call');

      expect(engine.requested.single.packageName, 'com.work.chat');
      expect(engine.requested.single.proved, isFalse);
      expect(engine.requested.single.friction, contains('temporary 15 minute'));

      final hasPass = await service.hasActivePass(packageName: 'com.work.chat');
      expect(hasPass, isTrue);

      final otherApp = await service.hasActivePass(
        packageName: 'com.social.media',
      );
      expect(otherApp, isFalse);
    });

    test(
      'requests daytime domain pass via cryptographic buddy proof',
      () async {
        final engine = FakeGeneralPassEngine(nowMs: testNowMs);
        final service = GeneralPassService(engine);

        final dummyProof = Uint8List.fromList([1, 2, 3, 4]);
        final lease = await service.requestPass(
          domain: 'docs.github.com',
          buddyProof: dummyProof,
          minutes: 30,
          reason: 'PR Review',
        );

        expect(lease.grantId, 'general-pass-1');
        expect(lease.planId, 'docs.github.com');
        expect(lease.startsAtUnixMs, Int64(testNowMs));
        expect(lease.endsAtUnixMs, Int64(testNowMs + 30 * 60 * 1000));
        expect(lease.grantedMinutes, 30);

        expect(engine.requested.single.domain, 'docs.github.com');
        expect(engine.requested.single.proved, isTrue);

        final hasPass = await service.hasActivePass(domain: 'docs.github.com');
        expect(hasPass, isTrue);
      },
    );

    test('rejects request with wrong friction confirmation phrase', () async {
      final engine = FakeGeneralPassEngine(nowMs: testNowMs);
      final service = GeneralPassService(engine);

      expect(
        () => service.requestPass(
          packageName: 'com.work.chat',
          typedFriction: 'wrong sentence',
          minutes: 15,
          reason: 'Work',
        ),
        throwsA(
          isA<PlatformException>().having(
            (e) => e.code,
            'code',
            'wrong_friction',
          ),
        ),
      );
    });

    test('rejects empty target or out of bounds duration', () {
      final engine = FakeGeneralPassEngine(nowMs: testNowMs);
      final service = GeneralPassService(engine);

      expect(
        () => service.requestPass(
          packageName: '',
          domain: '',
          minutes: 15,
          reason: 'None',
        ),
        throwsA(isA<ArgumentError>()),
      );

      expect(
        () => service.requestPass(
          packageName: 'com.work.chat',
          minutes: 0,
          reason: 'None',
        ),
        throwsA(isA<ArgumentError>()),
      );

      expect(
        () => service.requestPass(
          packageName: 'com.work.chat',
          minutes: 90,
          reason: 'None',
        ),
        throwsA(isA<ArgumentError>()),
      );
    });

    test('revokes daytime pass immediately', () async {
      final engine = FakeGeneralPassEngine(nowMs: testNowMs);
      final service = GeneralPassService(engine);

      final lease = await service.requestPass(
        packageName: 'com.work.chat',
        typedFriction: 'I understand this is a temporary 15 minute exception',
        minutes: 15,
        reason: 'Work',
      );

      expect(await service.hasActivePass(packageName: 'com.work.chat'), isTrue);
      expect((await service.activePasses()).length, 1);

      await service.revokePass(lease.grantId);

      expect(
        await service.hasActivePass(packageName: 'com.work.chat'),
        isFalse,
      );
      expect(await service.activePasses(), isEmpty);
    });
  });
}
