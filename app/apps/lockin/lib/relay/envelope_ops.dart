part of 'envelope.dart';

class AttestResult {
  AttestResult({required this.trust, required this.sharesAllowed});

  final String trust;
  final bool sharesAllowed;
}

class TransferSeal {
  TransferSeal({
    required this.sas,
    required this.senderX,
    required this.ephemeral,
    required this.nonce,
    required this.ciphertext,
    required this.signature,
  });

  final String sas;
  final List<int> senderX;
  final List<int> ephemeral;
  final List<int> nonce;
  final List<int> ciphertext;
  final List<int> signature;
}

extension EnvelopeBuddy on EnvelopeHelper {
  Future<String> safety(List<int> left, List<int> right) async {
    final response = await _call({
      'op': 'safety',
      'left': hexEncode(left),
      'right': hexEncode(right),
    });
    return _text(response, 'digits');
  }

  Future<AttestResult> attest({
    required List<int> report,
    required List<int> tlsSpki,
    required List<int> nonce,
    required String catalog,
  }) async {
    final response = await _call({
      'op': 'attest',
      'report': hexEncode(report),
      'tls_spki': hexEncode(tlsSpki),
      'nonce': hexEncode(nonce),
      'catalog': catalog,
    });
    return AttestResult(
      trust: _text(response, 'trust'),
      sharesAllowed: response['shares_allowed'] == true,
    );
  }

  Future<List<List<int>>> splitSecret({
    required List<int> secret,
    required int threshold,
    required int count,
  }) async {
    final response = await _call({
      'op': 'split',
      'secret': hexEncode(secret),
      'threshold': threshold,
      'count': count,
    });
    final shares = response['shares'];
    if (shares is! List) throw EnvelopeException('shares');
    return [
      for (final share in shares)
        if (share is String) unhex(share),
    ];
  }

  Future<List<int>> combineSecret({
    required List<List<int>> parts,
    required int threshold,
  }) async {
    final response = await _call({
      'op': 'combine',
      'parts': [for (final part in parts) hexEncode(part)],
      'threshold': threshold,
    });
    return unhex(_text(response, 'secret'));
  }

  Future<List<int>> newAccountKey() async {
    final response = await _call({'op': 'transfer', 'action': 'new'});
    return unhex(_text(response, 'account_key'));
  }

  Future<List<int>> transferWrap({
    required String keyId,
    required List<int> peerX,
  }) async {
    final response = await _call({
      'op': 'transfer',
      'action': 'wrap',
      'key_id': keyId,
      'peer_x': hexEncode(peerX),
    });
    return unhex(_text(response, 'key'));
  }

  Future<TransferSeal> transferSeal({
    required String keyId,
    required List<int> accountKey,
    required List<int> recipientX,
  }) async {
    final response = await _call({
      'op': 'transfer',
      'action': 'seal',
      'key_id': keyId,
      'account_key': hexEncode(accountKey),
      'recipient_x': hexEncode(recipientX),
    });
    return TransferSeal(
      sas: _text(response, 'sas'),
      senderX: unhex(_text(response, 'sender_x')),
      ephemeral: unhex(_text(response, 'ephemeral')),
      nonce: unhex(_text(response, 'nonce')),
      ciphertext: unhex(_text(response, 'ciphertext')),
      signature: unhex(_text(response, 'signature')),
    );
  }

  Future<String> transferSas({
    required List<int> senderX,
    required List<int> recipientX,
    required List<int> ephemeral,
  }) async {
    final response = await _call({
      'op': 'transfer',
      'action': 'sas',
      'sender_x': hexEncode(senderX),
      'recipient_x': hexEncode(recipientX),
      'ephemeral': hexEncode(ephemeral),
    });
    return _text(response, 'sas');
  }

  Future<({List<int> accountKey, String sas})> transferOpen({
    required String keyId,
    required List<int> senderEd,
    required List<int> senderX,
    required List<int> ephemeral,
    required List<int> nonce,
    required List<int> ciphertext,
    required List<int> signature,
  }) async {
    final response = await _call({
      'op': 'transfer',
      'action': 'open',
      'key_id': keyId,
      'sender_ed': hexEncode(senderEd),
      'sender_x': hexEncode(senderX),
      'ephemeral': hexEncode(ephemeral),
      'nonce': hexEncode(nonce),
      'ciphertext': hexEncode(ciphertext),
      'signature': hexEncode(signature),
    });
    return (
      accountKey: unhex(_text(response, 'account_key')),
      sas: _text(response, 'sas'),
    );
  }

  Future<({String key, List<int> authPublicKey})> recoveryGenerate() async {
    final response = await _call({'op': 'recovery_generate'});
    return (
      key: _text(response, 'key'),
      authPublicKey: unhex(_text(response, 'auth_pub')),
    );
  }

  Future<({String key, List<int> authPublicKey})> recoveryParse(
    String key,
  ) async {
    final response = await _call({'op': 'recovery_parse', 'key': key});
    return (
      key: _text(response, 'key'),
      authPublicKey: unhex(_text(response, 'auth_pub')),
    );
  }

  Future<({List<int> authPublicKey, List<int> signature})> recoverySign({
    required String key,
    required List<int> message,
  }) async {
    final response = await _call({
      'op': 'recovery_sign',
      'key': key,
      'message': hexEncode(message),
    });
    return (
      authPublicKey: unhex(_text(response, 'auth_pub')),
      signature: unhex(_text(response, 'signature')),
    );
  }

  Future<List<int>> recoveryWrap({
    required String key,
    required List<int> plaintext,
  }) async {
    final response = await _call({
      'op': 'recovery_wrap',
      'key': key,
      'plaintext': hexEncode(plaintext),
    });
    return unhex(_text(response, 'blob'));
  }

  Future<List<int>> recoveryUnwrap({
    required String key,
    required List<int> blob,
  }) async {
    final response = await _call({
      'op': 'recovery_unwrap',
      'key': key,
      'blob': hexEncode(blob),
    });
    return unhex(_text(response, 'plaintext'));
  }

  Future<List<int>> backupSeal({
    required String passphrase,
    required List<int> plaintext,
  }) async {
    final response = await _call({
      'op': 'backup_seal',
      'passphrase': passphrase,
      'plaintext': hexEncode(plaintext),
    });
    return unhex(_text(response, 'archive'));
  }

  Future<List<int>> backupOpen({
    required String passphrase,
    required List<int> archive,
  }) async {
    final response = await _call({
      'op': 'backup_open',
      'passphrase': passphrase,
      'archive': hexEncode(archive),
    });
    return unhex(_text(response, 'plaintext'));
  }
}
