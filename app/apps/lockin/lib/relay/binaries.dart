import 'dart:io';

String debugBinary(String name) {
  var dir = Directory.current;
  while (true) {
    final cargo = File('${dir.path}/Cargo.toml');
    final crates = Directory('${dir.path}/crates');
    if (cargo.existsSync() && crates.existsSync()) {
      final binary = File('${dir.path}/target/debug/$name');
      if (!binary.existsSync()) {
        throw StateError('missing ${binary.path}');
      }
      return binary.path;
    }
    final parent = dir.parent;
    if (parent.path == dir.path) throw StateError('missing $name');
    dir = parent;
  }
}

String repoFile(String relative) {
  var dir = Directory.current;
  while (true) {
    final cargo = File('${dir.path}/Cargo.toml');
    final crates = Directory('${dir.path}/crates');
    if (cargo.existsSync() && crates.existsSync()) {
      return '${dir.path}/$relative';
    }
    final parent = dir.parent;
    if (parent.path == dir.path) throw StateError('missing $relative');
    dir = parent;
  }
}
