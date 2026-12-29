import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/relay/envelope.dart';

void main() {
  test('decodeEnvelopeLine rejects a missing field', () {
    expect(
      () => decodeEnvelopeLine('{"version":$envelopeVersion}'),
      throwsA(
        isA<EnvelopeException>().having(
          (error) => error.message,
          'message',
          'ok',
        ),
      ),
    );
  });

  test('Mac FFI candidates include the bundled dylib names', () {
    final candidates = macFfiCandidates();
    expect(candidates, contains('liblockin_ffi.dylib'));
    expect(
      candidates.any((path) => path.endsWith('Frameworks/liblockin_ffi.dylib')),
      isTrue,
    );
  });

  test('decodeEnvelopeLine rejects a wrong version', () {
    final wrong = envelopeVersion + 1;
    expect(
      () => decodeEnvelopeLine('{"version":$wrong,"ok":true}'),
      throwsA(
        isA<EnvelopeException>().having(
          (error) => error.message,
          'message',
          'version',
        ),
      ),
    );
  });
}
