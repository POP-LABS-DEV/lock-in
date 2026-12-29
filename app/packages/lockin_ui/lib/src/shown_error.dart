import 'package:flutter/services.dart';

/// Plain sentence for an error shown in the UI.
///
/// gRPC failures and platform exceptions become short English. A sentence
/// that is already short is kept. A stack trace is not.
String shownError(Object error) {
  final known = _known(_blob(error));
  if (known != null) return known;
  final text = _plainText(error);
  if (_isHuman(text)) return text;
  return _fallback(text);
}

const _deadline =
    'The account server did not answer in time. A hanging route, including IPv6, can cause that.';

const _generic = 'Something went wrong.';

const _maxSentence = 160;
const _maxExtraLine = 80;

final _token = RegExp(r'^[A-Za-z0-9_.:/+-]+$');
final _letter = RegExp('[A-Za-z]');

String _blob(Object error) {
  if (error is! PlatformException) return error.toString();
  return [
    error.toString(),
    error.code,
    error.message ?? '',
    if (error.details != null) '${error.details}',
  ].join('\n');
}

String _plainText(Object error) {
  if (error is PlatformException) {
    final message = error.message?.trim() ?? '';
    if (message.isNotEmpty) return message;
    final code = error.code.trim();
    if (code.isNotEmpty) return code;
  }
  return error.toString().trim();
}

String? _known(String text) {
  final lower = text.toLowerCase();
  if (text.contains('DEADLINE_EXCEEDED') ||
      lower.contains('deadline exceeded')) {
    return _deadline;
  }
  if (text.contains('unknown_edit')) {
    return 'That pending change is already gone.';
  }
  if (text.contains('edit_pending')) {
    return 'A change is still waiting on this device.';
  }
  if (text.contains('MISSING_GRANT')) {
    return 'This needs an unlock first.';
  }
  if (text.contains('UNAUTHENTICATED')) {
    return "Sign in again. This device's session was refused.";
  }
  if (text.contains('PERMISSION_DENIED')) {
    return 'The account server refused this.';
  }
  if (text.contains('UNAVAILABLE')) {
    return 'Lock-In could not reach the account server.';
  }
  return null;
}

bool _isHuman(String text) {
  if (text.isEmpty || text.length > _maxSentence) return false;
  if (text.contains('\n') || text.contains('\r')) return false;
  if (_looksLikeDump(text) || _isToken(text)) return false;
  return text.contains(' ') && _letter.hasMatch(text);
}

bool _isToken(String text) => _token.hasMatch(text);

bool _looksLikeDump(String text) {
  final lower = text.toLowerCase();
  return lower.contains('grpc error') ||
      text.contains('PlatformException') ||
      text.contains('codeName:') ||
      text.contains('StackTrace') ||
      text.contains('#0') ||
      text.contains('.dart:');
}

String _fallback(String text) {
  final line = text.split(RegExp(r'\r?\n')).first.trim();
  if (!_canAppend(line)) return _generic;
  if (line == _generic || line == 'Something went wrong') return _generic;
  final sentence =
      line.endsWith('.') || line.endsWith('!') || line.endsWith('?')
      ? line
      : '$line.';
  return '$_generic $sentence';
}

bool _canAppend(String line) {
  if (line.isEmpty || line.length > _maxExtraLine) return false;
  if (_looksLikeDump(line) || _isToken(line)) return false;
  return line.contains(' ') && _letter.hasMatch(line);
}
