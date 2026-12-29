import 'package:lockin_proto/lockin_proto.dart';

/// App keys named by live [ActiveBlocks]. Hosts and lists stay off this list
/// because Screen Time shields apps, not Safari sites.
List<String> iosActiveAppKeys(ActiveBlocks blocks) {
  final keys = <String>[];
  for (final block in blocks.blocks) {
    if (block.targetKey.isEmpty) continue;
    final kind = block.targetKind;
    if (kind.isEmpty || kind == 'app' || kind == 'app_list' || kind == 'rule') {
      keys.add(block.targetKey);
    }
  }
  return keys;
}

String iosShieldExplanation(ActiveBlocks blocks) {
  final lines = <String>[];
  for (final block in blocks.blocks) {
    final rule = block.reason.isNotEmpty ? block.reason : block.title;
    if (rule.isEmpty) continue;
    if (block.targetKey.isEmpty) {
      lines.add(rule);
    } else {
      lines.add('$rule: ${block.targetKey}');
    }
  }
  return lines.join('\n');
}
