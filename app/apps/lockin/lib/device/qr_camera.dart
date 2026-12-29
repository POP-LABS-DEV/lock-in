import 'package:flutter/material.dart';
import 'package:flutter_zxing/scanner.dart';

import '../platform/capabilities.dart';

/// Live camera. Gallery goldens and widget tests do not construct this.
class QrCamera extends StatefulWidget {
  const QrCamera({super.key, required this.onCode});

  final ValueChanged<String> onCode;

  @override
  State<QrCamera> createState() => _QrCameraState();
}

class _QrCameraState extends State<QrCamera> {
  var _sent = false;

  void _detect(BarcodeCapture capture) {
    if (_sent) return;
    for (final code in capture.barcodes) {
      final text = code.text;
      if (text.isEmpty) continue;
      _sent = true;
      widget.onCode(text);
      return;
    }
  }

  @override
  Widget build(BuildContext context) {
    if (!PlatformCapabilities.supportsCameraQrScan) {
      return const Center(
        child: Padding(
          padding: EdgeInsets.all(24),
          child: Text(
            'Camera QR scanning is available on Android, iPhone, and Mac. On Linux, display this computer\'s QR code or enter a 6-digit pairing code.',
            textAlign: TextAlign.center,
          ),
        ),
      );
    }
    return BarcodeScanner(onDetect: _detect);
  }
}

/// Production route passes this. Tests leave the page camera null.
Widget qrCamera(ValueChanged<String> onCode) => QrCamera(onCode: onCode);
