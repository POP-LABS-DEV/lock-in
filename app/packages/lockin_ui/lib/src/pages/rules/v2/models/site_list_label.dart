const _listPrefix = 'lock-in.extension.list.';

/// Catalog names for installed site lists. The selector label is "Block site list".
const siteListNames = <String, String>{
  'abuse': 'Abuse',
  'ads': 'Ads',
  'porn': 'Adult',
  'crypto': 'Crypto',
  'drugs': 'Drugs',
  'facebook': 'Facebook',
  'fraud': 'Fraud',
  'gambling': 'Gambling',
  'malware': 'Malware',
  'phishing': 'Phishing',
  'piracy': 'Piracy',
  'ransomware': 'Ransomware',
  'redirect': 'Redirect',
  'scam': 'Scam',
  'tiktok': 'TikTok',
  'torrent': 'Torrent',
  'tracking': 'Tracking',
  'twitter': 'Twitter',
  'basic': 'Basic',
  'smart-tv': 'Smart TV',
  'vaping': 'Vaping',
  'whatsapp': 'WhatsApp',
  'streaming-sites': 'Streaming Sites',
  'anime-sites': 'Anime Sites',
  'cartoon-sites': 'Cartoon Sites',
  'tv-drama-sites': 'TV & Drama Sites',
  'live-tv-sports': 'Live TV & Sports',
  'torrent-sites': 'Torrent Sites',
  'download-sites': 'Download Sites',
};

/// Name shown for a target. A generic site-list label becomes the list's name.
String targetDisplayName({
  required String kind,
  required String id,
  required String label,
  String? extensionId,
}) {
  if (kind != 'list') return label;
  final slug = siteListSlug(id: id, extensionId: extensionId);
  final known = siteListNames[slug];
  final stored = label.trim();
  final generic =
      stored.isEmpty || stored == 'Block site list' || stored == slug;
  if (known != null && generic) return known;
  if (stored.isNotEmpty && stored != 'Block site list') return stored;
  return known ?? (slug.isEmpty ? 'Site list' : slug);
}

String siteListSlug({required String id, String? extensionId}) {
  final owner = extensionId ?? '';
  if (owner.startsWith(_listPrefix)) {
    final slug = owner.substring(_listPrefix.length);
    if (slug.isNotEmpty) return slug;
  }
  return id;
}

/// Host stored for a list exception. `www.thp.ca` and a pasted URL become `thp.ca`.
///
/// A bare domain covers its subdomains. Null means the text is not a domain.
String? normalizeExceptionHost(String raw) {
  var text = raw.trim().toLowerCase();
  if (text.isEmpty) return null;
  final scheme = text.indexOf('://');
  if (scheme >= 0) text = text.substring(scheme + 3);
  text = text.split('/').first.split('?').first.split('#').first;
  if (text.contains('@')) text = text.split('@').last;
  text = text.trim();
  if (text.startsWith('[')) {
    final end = text.indexOf(']');
    if (end <= 1) return null;
    text = text.substring(1, end);
  } else {
    final colon = text.lastIndexOf(':');
    if (colon > 0 && int.tryParse(text.substring(colon + 1)) != null) {
      text = text.substring(0, colon);
    }
  }
  while (text.startsWith('www.')) {
    text = text.substring(4);
  }
  text = text.replaceAll(RegExp(r'\.+$'), '');
  if (text.isEmpty || text.contains(' ') || !text.contains('.')) return null;
  if (text.contains('*') && !text.startsWith('*.')) return null;
  if (text.startsWith('*.') && text.substring(2).isEmpty) return null;
  return text;
}
