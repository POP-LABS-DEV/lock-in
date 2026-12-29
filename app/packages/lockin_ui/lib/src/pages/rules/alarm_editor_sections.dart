part of 'alarm_editor_screen.dart';

class _AlarmSectionCard extends StatelessWidget {
  const _AlarmSectionCard({
    required this.icon,
    required this.title,
    this.subtitle,
    required this.children,
  });

  final IconData icon;
  final String title;
  final String? subtitle;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final sub = subtitle;
    return LockinCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              IconBadge(
                icon: icon,
                tone: LockinTone.accent,
                tinted: true,
                size: 34,
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(title, style: LockinType.title(palette)),
                    if (sub != null)
                      Text(sub, style: LockinType.small(palette)),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: 14),
          ...children,
        ],
      ),
    );
  }
}

class _AlarmStopQuietCard extends StatelessWidget {
  const _AlarmStopQuietCard({
    required this.clauses,
    required this.stopIndex,
    required this.signals,
    required this.profiles,
    required this.canPickApps,
    required this.onAdd,
    required this.onChange,
    required this.onRemove,
    required this.onPickApps,
  });

  final List<AlarmClauseDraft> clauses;
  final int stopIndex;
  final List<AlarmSignalChoice> signals;
  final Map<String, String> profiles;
  final bool canPickApps;
  final ValueChanged<AlarmClauseDraft> onAdd;
  final void Function(int index, AlarmClauseDraft next) onChange;
  final ValueChanged<int> onRemove;
  final ValueChanged<int> onPickApps;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final quietKinds = {
      for (final c in clauses)
        if (c.role == AlarmRole.quietWhile) c.kind,
    };
    return _AlarmSectionCard(
      icon: Icons.rule_rounded,
      title: 'Stop & Quiet Rules',
      children: [
        Text('STOP WHEN', style: LockinType.caption(palette)),
        const SizedBox(height: 8),
        if (stopIndex >= 0)
          AlarmClause(
            draft: clauses[stopIndex],
            signals: signals,
            profiles: profiles,
            onChanged: (next) => onChange(stopIndex, next),
            onRemove: () => onRemove(stopIndex),
            onPickApps: canPickApps ? () => onPickApps(stopIndex) : null,
          )
        else
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              if (signals.isNotEmpty)
                LockinChip(
                  label: 'Signal done',
                  onTap: () {
                    final s = signals.first;
                    onAdd(
                      AlarmClauseDraft(
                        role: AlarmRole.ringWhen,
                        kind: AlarmClauseKind.signalDone,
                        signalExtensionId: s.extensionId,
                        signalId: s.id,
                        signalLabel: s.label,
                      ),
                    );
                  },
                ),
              LockinChip(
                label: 'App time',
                onTap: () => onAdd(
                  const AlarmClauseDraft(
                    role: AlarmRole.ringWhen,
                    kind: AlarmClauseKind.quotaReached,
                  ),
                ),
              ),
            ],
          ),
        const SizedBox(height: 14),
        Divider(color: palette.line, height: 1),
        const SizedBox(height: 14),
        Text('QUIET WHEN', style: LockinType.caption(palette)),
        const SizedBox(height: 8),
        for (var i = 0; i < clauses.length; i++)
          if (clauses[i].role == AlarmRole.quietWhile)
            Padding(
              padding: const EdgeInsets.only(bottom: 10),
              child: clauses[i].kind == AlarmClauseKind.appOpen
                  ? _QuietAppsCard(
                      clause: clauses[i],
                      onRemove: () => onRemove(i),
                      onPickApps: canPickApps ? () => onPickApps(i) : null,
                    )
                  : AlarmClause(
                      draft: clauses[i],
                      signals: signals,
                      profiles: profiles,
                      onChanged: (next) => onChange(i, next),
                      onRemove: () => onRemove(i),
                    ),
            ),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            if (!quietKinds.contains(AlarmClauseKind.appOpen))
              LockinChip(
                label: 'While an app is open',
                onTap: () => onAdd(
                  const AlarmClauseDraft(
                    role: AlarmRole.quietWhile,
                    kind: AlarmClauseKind.appOpen,
                  ),
                ),
              ),
            if (!quietKinds.contains(AlarmClauseKind.profile) &&
                profiles.isNotEmpty)
              LockinChip(
                label: 'While a profile is on',
                onTap: () {
                  final e = profiles.entries.first;
                  onAdd(
                    AlarmClauseDraft(
                      role: AlarmRole.quietWhile,
                      kind: AlarmClauseKind.profile,
                      profileId: e.key,
                      profileLabel: e.value.isEmpty
                          ? 'Untitled profile'
                          : e.value,
                    ),
                  );
                },
              ),
            if (!quietKinds.contains(AlarmClauseKind.window))
              LockinChip(
                label: 'During a window',
                onTap: () => onAdd(
                  const AlarmClauseDraft(
                    role: AlarmRole.quietWhile,
                    kind: AlarmClauseKind.window,
                    startMinute: 7 * 60,
                    endMinute: 8 * 60,
                  ),
                ),
              ),
          ],
        ),
      ],
    );
  }
}

class _QuietAppsCard extends StatelessWidget {
  const _QuietAppsCard({
    required this.clause,
    required this.onRemove,
    this.onPickApps,
  });

  final AlarmClauseDraft clause;
  final VoidCallback onRemove;
  final VoidCallback? onPickApps;

  @override
  Widget build(BuildContext context) {
    final names = [
      for (final t in clause.targets)
        if (t.name.isNotEmpty) t.name else t.package,
    ].where((n) => n.isNotEmpty).join(', ');
    return LockinGroup(
      children: [
        GroupRow(
          icon: Icons.apps_outlined,
          title: 'While an app is open',
          subtitle: alarmClauseSentence(clause),
          trailing: LockinButton(
            label: 'Remove',
            kind: LockinButtonKind.quiet,
            onPressed: onRemove,
          ),
        ),
        Container(
          padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
          child: SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: names.isEmpty ? 'Choose apps' : names,
              kind: LockinButtonKind.secondary,
              icon: Icons.apps_outlined,
              onPressed: onPickApps,
            ),
          ),
        ),
      ],
    );
  }
}
