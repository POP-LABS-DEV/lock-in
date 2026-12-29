/// A single domain entry in the catalog.
class DomainCatalogEntry {
  const DomainCatalogEntry({
    required this.domain,
    required this.displayName,
    required this.source,
    this.isAllowed = false,
  });

  final String domain; // e.g., "instagram.com"
  final String displayName; // e.g., "Instagram"
  final String
  source; // "popular" | "blocklist:adult" | "site_list:anime-sites"
  final bool isAllowed; // User has explicitly allowed this host

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is DomainCatalogEntry &&
          runtimeType == other.runtimeType &&
          domain == other.domain &&
          source == other.source;

  @override
  int get hashCode => Object.hash(domain, source);

  @override
  String toString() => 'DomainCatalogEntry($domain, $displayName, $source)';
}

/// Catalog of domains grouped by source.
class DomainCatalog {
  const DomainCatalog({
    this.popular = const [],
    this.blocklists = const [],
    this.siteCollections = const [],
  });

  final List<DomainCatalogEntry> popular;
  final List<DomainCatalogEntry> blocklists;
  final List<DomainCatalogEntry> siteCollections;

  /// All entries flattened.
  List<DomainCatalogEntry> get all => [
    ...popular,
    ...blocklists,
    ...siteCollections,
  ];

  /// Whether the catalog has any entries.
  bool get isEmpty =>
      popular.isEmpty && blocklists.isEmpty && siteCollections.isEmpty;

  /// Whether the catalog has any non-empty sections.
  bool get hasAnySection =>
      popular.isNotEmpty || blocklists.isNotEmpty || siteCollections.isNotEmpty;
}
