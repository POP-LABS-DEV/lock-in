import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

/// Extracts the domain catalog from a policy bundle.
DomainCatalog extractDomainCatalog(PolicyBundle bundle) {
  if (!bundle.hasWeb()) {
    return DomainCatalog(popular: _buildPopularEntries());
  }

  final web = bundle.web;
  final popular = _buildPopularEntries();
  final blocklists = _buildBlocklistEntries(web);
  final siteCollections = web.hasFmhy()
      ? _buildSiteCollectionEntries(web)
      : <DomainCatalogEntry>[];

  return DomainCatalog(
    popular: popular,
    blocklists: blocklists,
    siteCollections: siteCollections,
  );
}

List<DomainCatalogEntry> _buildPopularEntries() {
  return [
    for (final entry in PopularTargets.hosts)
      DomainCatalogEntry(
        domain: entry.host,
        displayName: entry.label,
        source: 'popular',
      ),
  ];
}

List<DomainCatalogEntry> _buildBlocklistEntries(WebConfig web) {
  final entries = <DomainCatalogEntry>[];
  final allowedHosts = <String>{};

  // Collect all allowed hosts across subscriptions
  for (final sub in web.lists) {
    allowedHosts.addAll(sub.allowedHosts);
  }

  for (final sub in web.lists) {
    if (sub.hostCount <= 0) continue;

    // Note: The actual hosts live in sidecar index files (not in the bundle).
    // We only have the subscription metadata here (id, title, hostCount).
    // For the catalog, we create a placeholder entry per subscription that
    // represents "all hosts in this list except allowed".
    // The UI can show the subscription as a group; tapping it would need
    // to load the actual hosts from the index (future enhancement).
    //
    // For now, we add a representative entry per subscription showing the
    // category. The user can still manually type domains from these lists.
    final categoryId = sub.categoryId;
    if (categoryId.isNotEmpty) {
      entries.add(
        DomainCatalogEntry(
          domain: '$categoryId:${sub.id}',
          displayName: sub.title.isNotEmpty ? sub.title : sub.id,
          source: 'blocklist:$categoryId',
          isAllowed: false,
        ),
      );
    }
  }

  return entries;
}

List<DomainCatalogEntry> _buildSiteCollectionEntries(WebConfig web) {
  final entries = <DomainCatalogEntry>[];
  final collections = web.fmhy;
  if (!web.hasFmhy()) return entries;

  for (final type in collections.types) {
    if (type.hostCount <= 0) continue;

    // Actual hosts are in site-lists sidecar files.
    // We add a representative entry per site collection category.
    entries.add(
      DomainCatalogEntry(
        domain: 'site_list:${type.id}',
        displayName: type.title.isNotEmpty ? type.title : type.id,
        source: 'site_list:${type.id}',
        isAllowed: false,
      ),
    );
  }

  return entries;
}
