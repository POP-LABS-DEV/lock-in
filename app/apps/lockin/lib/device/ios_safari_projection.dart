/// Safari applies this projection. It does not decide policy.
class IosSafariProjection {
  const IosSafariProjection({required this.revision, required this.hosts});

  final int revision;
  final List<String> hosts;

  bool blocks(String host) {
    final needle = host.trim().toLowerCase();
    if (needle.isEmpty) return false;
    for (final rule in hosts) {
      if (needle == rule || needle.endsWith('.$rule')) return true;
    }
    return false;
  }
}

IosSafariProjection iosSafariProjection({
  required int revision,
  required List<String> hosts,
}) {
  final cleaned = [
    for (final host in hosts)
      if (host.trim().isNotEmpty) host.trim().toLowerCase(),
  ]..sort();
  return IosSafariProjection(revision: revision, hosts: cleaned);
}

String iosContentBlockerJson(List<String> hosts) {
  final cleaned = [
    for (final host in hosts)
      if (host.trim().isNotEmpty) host.trim().toLowerCase(),
  ];
  if (cleaned.isEmpty) {
    return '[{"trigger":{"url-filter":".*","if-domain":["*invalid.lockin.invalid"]},"action":{"type":"ignore-previous-rules"}}]';
  }
  final rules = [
    for (final host in cleaned)
      '{"trigger":{"url-filter":".*","if-domain":["*$host"]},"action":{"type":"block"}}',
  ];
  return '[${rules.join(',')}]';
}

/// Safari heartbeat is fresh when the stamp is inside [windowMs] of [nowMs].
bool iosSafariHeartbeatFresh({
  required int stampMs,
  required int nowMs,
  int windowMs = 120000,
}) {
  return stampMs > 0 && nowMs >= stampMs && (nowMs - stampMs) < windowMs;
}

/// iOS Chrome and Firefox cannot load the Safari extension.
const iosUnsupportedBrowsers = <String, String>{
  'com.google.chrome.ios': 'engine',
  'org.mozilla.ios.Firefox': 'engine',
};

const iosUnsupportedApiCode = 'unsupported';
