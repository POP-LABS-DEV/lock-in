import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../type.dart';
import 'v2/models/site_list_label.dart';

/// Domains this site list leaves open. A domain covers its subdomains.
///
/// Done returns the hosts. Dismissing the sheet returns null.
Future<List<String>?> showSiteListExceptionsSheet(
  BuildContext context, {
  required String name,
  required List<String> hosts,
}) {
  return showModalBottomSheet<List<String>>(
    context: context,
    backgroundColor: Colors.transparent,
    isScrollControlled: true,
    builder: (context) => SiteListExceptionsSheet(name: name, hosts: hosts),
  );
}

class SiteListExceptionsSheet extends StatefulWidget {
  const SiteListExceptionsSheet({
    super.key,
    required this.name,
    required this.hosts,
    this.onDone,
  });

  final String name;
  final List<String> hosts;

  /// Set by a golden. The modal pops the hosts when this is null.
  final ValueChanged<List<String>>? onDone;

  @override
  State<SiteListExceptionsSheet> createState() =>
      _SiteListExceptionsSheetState();
}

class _SiteListExceptionsSheetState extends State<SiteListExceptionsSheet> {
  late final List<String> _hosts = [...widget.hosts];
  final TextEditingController _field = TextEditingController();
  final FocusNode _focus = FocusNode();

  @override
  void dispose() {
    _field.dispose();
    _focus.dispose();
    super.dispose();
  }

  void _add(String raw) {
    final host = normalizeExceptionHost(raw);
    if (host == null) return;
    if (!_hosts.contains(host)) {
      setState(() => _hosts.add(host));
    }
    _field.clear();
    _focus.requestFocus();
  }

  void _done() {
    _add(_field.text);
    final hosts = List<String>.unmodifiable(_hosts);
    final done = widget.onDone;
    if (done != null) {
      done(hosts);
      return;
    }
    Navigator.of(context).pop(hosts);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final bottom = MediaQuery.paddingOf(context).bottom;
    final insets = MediaQuery.viewInsetsOf(context).bottom;
    final available = MediaQuery.sizeOf(context).height - insets;
    return Padding(
      padding: EdgeInsets.only(bottom: insets),
      child: ConstrainedBox(
        constraints: BoxConstraints(maxHeight: available),
        child: SingleChildScrollView(
          child: Material(
            color: palette.surface,
            shape: RoundedRectangleBorder(
              borderRadius: const BorderRadius.vertical(
                top: Radius.circular(24),
              ),
              side: BorderSide(color: palette.line),
            ),
            clipBehavior: Clip.antiAlias,
            child: Padding(
              padding: EdgeInsets.fromLTRB(20, 18, 20, 16 + bottom),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    '${widget.name} Exceptions',
                    style: LockinType.title(palette),
                  ),
                  const SizedBox(height: 6),
                  Text(
                    'These sites stay open on this list. A domain covers its subdomains.',
                    style: LockinType.small(palette).copyWith(height: 1.35),
                  ),
                  if (_hosts.isNotEmpty) ...[
                    const SizedBox(height: 12),
                    Wrap(
                      spacing: 6,
                      runSpacing: 6,
                      children: [
                        for (final host in _hosts)
                          Container(
                            padding: const EdgeInsets.fromLTRB(10, 5, 6, 5),
                            decoration: BoxDecoration(
                              color: palette.surfaceHigh.withValues(
                                alpha: 0.65,
                              ),
                              borderRadius: BorderRadius.circular(
                                LockinRadius.pill,
                              ),
                              border: Border.all(color: palette.line),
                            ),
                            child: Row(
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                Text(
                                  host,
                                  style: LockinType.small(palette)
                                      .copyWith(color: palette.text),
                                ),
                                const SizedBox(width: 4),
                                InkWell(
                                  onTap: () =>
                                      setState(() => _hosts.remove(host)),
                                  child: Icon(
                                    Icons.close_rounded,
                                    size: 14,
                                    color: palette.muted,
                                  ),
                                ),
                              ],
                            ),
                          ),
                      ],
                    ),
                  ],
                  const SizedBox(height: 12),
                  Row(
                    children: [
                      Expanded(
                        child: TextField(
                          key: const Key('list-exception-field'),
                          controller: _field,
                          focusNode: _focus,
                          textInputAction: TextInputAction.done,
                          autocorrect: false,
                          style: LockinType.body(palette),
                          decoration: InputDecoration(
                            hintText: 'thp.ca',
                            hintStyle: LockinType.small(palette)
                                .copyWith(color: palette.faint),
                            filled: true,
                            fillColor: palette.surfaceHigh.withValues(
                              alpha: 0.45,
                            ),
                            isDense: true,
                            border: OutlineInputBorder(
                              borderRadius: BorderRadius.circular(12),
                              borderSide: BorderSide(color: palette.line),
                            ),
                          ),
                          onSubmitted: _add,
                        ),
                      ),
                      const SizedBox(width: 8),
                      LockinButton(
                        key: const Key('list-exception-add'),
                        label: 'Add',
                        kind: LockinButtonKind.secondary,
                        onPressed: () => _add(_field.text),
                      ),
                    ],
                  ),
                  const SizedBox(height: 14),
                  LockinButton(
                    key: const Key('list-exception-done'),
                    label: 'Done',
                    onPressed: _done,
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
