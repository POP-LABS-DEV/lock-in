/// The two Freepik weight files offered by the shipped Adult Screen Check catalog.
enum AdultScreenWeights {
  fp16('FP16', 'Smaller Freepik download.'),
  fp32('FP32', 'Full-precision Freepik weights. Larger download.');

  const AdultScreenWeights(this.precision, this.description);

  final String precision;
  final String description;

  String get label => 'Freepik $precision';

  /// Older policies may store `int8`, which selects the same file as `fp16`.
  static AdultScreenWeights? fromWire(String? variant) => switch (variant) {
    'int8' || 'fp16' => fp16,
    'fp32' => fp32,
    _ => null,
  };
}
