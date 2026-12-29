import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../components/charts/duration_label.dart';
import '../../../components/charts/ranked_app_row.dart';
import '../../../lockin_card.dart';
import '../../../lockin_pill.dart';
import '../../../type.dart';
import '../review_week.dart';
import '../target_icons.dart';

enum _AppSort { time, opens }

/// Ranked app usage card with sort toggle (`Time` / `Opens`), real launcher
/// icons, proportional share bars, and expandable list.
class ReviewAppsCard extends StatefulWidget {
  const ReviewAppsCard({
    super.key,
    required this.apps,
    required this.totalMs,
    this.title = 'Top Apps',
    this.onSelectApp,
  });

  final List<AppUsageEntry> apps;
  final int totalMs;
  final String title;
  final ValueChanged<AppUsageEntry>? onSelectApp;

  @override
  State<ReviewAppsCard> createState() => _ReviewAppsCardState();
}

class _ReviewAppsCardState extends State<ReviewAppsCard> {
  _AppSort _sort = _AppSort.time;
  bool _expanded = false;

  static const _initialLimit = 6;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    if (widget.apps.isEmpty) return const SizedBox.shrink();

    final hasOpens = widget.apps.any((a) => a.opens > 0);
    final sorted = [...widget.apps];
    if (_sort == _AppSort.opens && hasOpens) {
      sorted.sort((a, b) {
        final cmp = b.opens.compareTo(a.opens);
        return cmp != 0 ? cmp : b.foregroundMs.compareTo(a.foregroundMs);
      });
    } else {
      sorted.sort((a, b) => b.foregroundMs.compareTo(a.foregroundMs));
    }

    final totalMs = widget.totalMs > 0
        ? widget.totalMs
        : sorted.fold<int>(0, (s, a) => s + a.foregroundMs);
    final totalOpens = sorted.fold<int>(0, (s, a) => s + a.opens);
    final visible = _expanded ? sorted : sorted.take(_initialLimit).toList();
    final canExpand = sorted.length > _initialLimit;

    return LockinCard(
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(14, 13, 12, 10),
            child: Row(
              children: [
                Expanded(
                  child: Row(
                    children: [
                      Flexible(
                        child: Text(
                          widget.title,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: LockinType.title(palette)
                              .copyWith(fontSize: 15),
                        ),
                      ),
                      const SizedBox(width: 8),
                      LockinPill(label: '${sorted.length}'),
                    ],
                  ),
                ),
                if (hasOpens) ...[
                  const SizedBox(width: 8),
                  _SortToggle(
                    selected: _sort,
                    palette: palette,
                    onChanged: (next) => setState(() => _sort = next),
                  ),
                ],
              ],
            ),
          ),
          Divider(height: 1, color: palette.line),
          for (var i = 0; i < visible.length; i++) ...[
            if (i > 0)
              Divider(
                key: ValueKey('app-div-${visible[i].appId}-$i'),
                height: 1,
                indent: 64,
                endIndent: 14,
                color: palette.line.withValues(alpha: 0.7),
              ),
            RankedAppRow(
              key: ValueKey(
                _uniqueRowKey('app-row', visible[i].appId, visible, i),
              ),
              name: visible[i].name,
              foregroundMs: visible[i].foregroundMs,
              share: _sort == _AppSort.opens && totalOpens > 0
                  ? visible[i].opens / totalOpens
                  : (totalMs > 0 ? visible[i].foregroundMs / totalMs : 0.0),
              icon: visible[i].icon,
              image: visible[i].image,
              opens: visible[i].opens,
              blocks: visible[i].blocks,
              category: visible[i].category,
              hasRule: visible[i].hasRule,
              onTap: widget.onSelectApp == null
                  ? null
                  : () => widget.onSelectApp!(visible[i]),
            ),
          ],
          if (canExpand) ...[
            Divider(height: 1, color: palette.line),
            InkWell(
              onTap: () => setState(() => _expanded = !_expanded),
              child: Padding(
                padding: const EdgeInsets.symmetric(vertical: 11),
                child: Row(
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: [
                    Text(
                      _expanded
                          ? 'Show fewer'
                          : 'Show all ${sorted.length} apps',
                      style: LockinType.small(palette).copyWith(
                        color: palette.accent,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    const SizedBox(width: 4),
                    Icon(
                      _expanded
                          ? Icons.keyboard_arrow_up_rounded
                          : Icons.keyboard_arrow_down_rounded,
                      size: 16,
                      color: palette.accent,
                    ),
                  ],
                ),
              ),
            ),
          ],
        ],
      ),
    );
  }
}

class _SortToggle extends StatelessWidget {
  const _SortToggle({
    required this.selected,
    required this.palette,
    required this.onChanged,
  });

  final _AppSort selected;
  final LockinPalette palette;
  final ValueChanged<_AppSort> onChanged;

  @override
  Widget build(BuildContext context) {
    Widget chip(_AppSort mode, String label) {
      final active = selected == mode;
      return GestureDetector(
        onTap: () => onChanged(mode),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 4),
          decoration: BoxDecoration(
            color: active ? palette.accent : Colors.transparent,
            borderRadius: BorderRadius.circular(LockinRadius.pill),
          ),
          child: Text(
            label,
            style: LockinType.small(palette).copyWith(
              fontSize: 11.5,
              fontWeight: FontWeight.w600,
              color: active ? palette.onAccent : palette.muted,
            ),
          ),
        ),
      );
    }

    return Container(
      padding: const EdgeInsets.all(2),
      decoration: BoxDecoration(
        color: palette.surfaceHigh,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        border: Border.all(color: palette.line),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [chip(_AppSort.time, 'Time'), chip(_AppSort.opens, 'Opens')],
      ),
    );
  }
}

/// Compact card displaying top visited browser domains from `UsageSample.host`.
class ReviewSitesCard extends StatelessWidget {
  const ReviewSitesCard({
    super.key,
    required this.sites,
    this.siteIcons = const {},
    this.nsfwHosts = const {},
    this.onSelectSite,
  });

  final List<SiteUsageEntry> sites;
  final Map<String, Uint8List> siteIcons;
  final Set<String> nsfwHosts;
  final ValueChanged<SiteUsageEntry>? onSelectSite;

  Uint8List? _safeIconFor(String host) {
    final norm = normalizeWebsiteHost(host);
    if (nsfwHosts.contains(host) ||
        (norm != null && nsfwHosts.contains(norm)) ||
        isSuspectedNsfwHostLocal(host)) {
      return null;
    }
    final bytes = siteIcons[host] ?? (norm != null ? siteIcons[norm] : null);
    return (bytes != null && bytes.isNotEmpty) ? bytes : null;
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    if (sites.isEmpty) return const SizedBox.shrink();
    final total = sites.fold<int>(0, (s, e) => s + e.foregroundMs);
    return LockinCard(
      padding: EdgeInsets.zero,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(14, 13, 14, 10),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    'Top Websites',
                    style: LockinType.title(palette).copyWith(fontSize: 15),
                  ),
                ),
                LockinPill(
                  label: formatDurationMs(total),
                  icon: Icons.language_rounded,
                  tone: LockinTone.info,
                ),
              ],
            ),
          ),
          Divider(height: 1, color: palette.line),
          for (var i = 0; i < sites.length; i++) ...[
            if (i > 0)
              Divider(
                key: ValueKey('site-div-${sites[i].host}-$i'),
                height: 1,
                indent: 52,
                endIndent: 14,
                color: palette.line.withValues(alpha: 0.7),
              ),
            _SiteRow(
              key: ValueKey(
                _uniqueSiteKey('site-row', sites[i].host, sites, i),
              ),
              site: sites[i],
              image: _safeIconFor(sites[i].host),
              share: total > 0 ? sites[i].foregroundMs / total : 0,
              palette: palette,
              onSelect: onSelectSite == null
                  ? null
                  : () => onSelectSite!(sites[i]),
            ),
          ],
        ],
      ),
    );
  }
}

class _SiteRow extends StatelessWidget {
  const _SiteRow({
    super.key,
    required this.site,
    required this.share,
    required this.palette,
    this.image,
    this.onSelect,
  });

  final SiteUsageEntry site;
  final Uint8List? image;
  final double share;
  final LockinPalette palette;
  final VoidCallback? onSelect;

  Widget _globe() => Container(
    width: 30,
    height: 30,
    alignment: Alignment.center,
    decoration: BoxDecoration(
      color: palette.tint(palette.info, 0.14),
      borderRadius: BorderRadius.circular(8),
    ),
    child: Icon(Icons.public_rounded, size: 16, color: palette.info),
  );

  Widget _icon() {
    final bytes = image;
    if (bytes == null || bytes.isEmpty) return _globe();
    final radius = BorderRadius.circular(8);
    return SizedBox.square(
      dimension: 30,
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: palette.surfaceHigh,
          borderRadius: radius,
          border: Border.all(
            color: palette.line.withValues(alpha: 0.7),
            width: 0.75,
          ),
        ),
        child: ClipRRect(
          borderRadius: radius,
          child: Image.memory(
            bytes,
            width: 30,
            height: 30,
            fit: BoxFit.cover,
            filterQuality: FilterQuality.medium,
            gaplessPlayback: true,
            errorBuilder: (_, _, _) => _globe(),
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final row = Padding(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
      child: Row(
        children: [
          _icon(),
          const SizedBox(width: 10),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        site.host,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: LockinType.title(palette)
                            .copyWith(fontSize: 13.5),
                      ),
                    ),
                    const SizedBox(width: 8),
                    Text(
                      formatDurationMs(site.foregroundMs),
                      style: LockinType.small(palette).copyWith(
                        color: palette.text,
                        fontWeight: FontWeight.w700,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                  ],
                ),
                const SizedBox(height: 5),
                ClipRRect(
                  borderRadius: BorderRadius.circular(LockinRadius.pill),
                  child: SizedBox(
                    height: 3.5,
                    child: ColoredBox(
                      color: palette.surfaceHigh,
                      child: Align(
                        alignment: Alignment.centerLeft,
                        child: FractionallySizedBox(
                          widthFactor: share.clamp(0.03, 1.0),
                          heightFactor: 1,
                          child: ColoredBox(color: palette.info),
                        ),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
          if (onSelect != null) ...[
            const SizedBox(width: 6),
            Icon(Icons.chevron_right_rounded, size: 18, color: palette.faint),
          ],
        ],
      ),
    );
    final select = onSelect;
    if (select == null) return row;
    return Material(
      color: Colors.transparent,
      child: InkWell(onTap: select, child: row),
    );
  }
}

String _uniqueRowKey(
  String prefix,
  String id,
  List<AppUsageEntry> items,
  int index,
) {
  var seen = 0;
  for (var i = 0; i < index; i++) {
    if (items[i].appId == id) seen++;
  }
  return seen == 0 ? '$prefix-$id' : '$prefix-$id-$seen';
}

String _uniqueSiteKey(
  String prefix,
  String host,
  List<SiteUsageEntry> items,
  int index,
) {
  var seen = 0;
  for (var i = 0; i < index; i++) {
    if (items[i].host == host) seen++;
  }
  return seen == 0 ? '$prefix-$host' : '$prefix-$host-$seen';
}
