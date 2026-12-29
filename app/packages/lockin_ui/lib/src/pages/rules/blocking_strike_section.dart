part of 'blocking_defaults_screen.dart';

class _StrikeSuspensionSection extends StatelessWidget {
  const _StrikeSuspensionSection({
    required this.strike,
    required this.onMutate,
    required this.onPickWindow,
    required this.onPickDuration,
  });

  final PackageStrikePolicy strike;
  final ValueChanged<void Function(PackageStrikePolicy p)> onMutate;
  final VoidCallback onPickWindow;
  final VoidCallback onPickDuration;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final strikes = strike.maxStrikes.clamp(1, 20);
    Widget toggleRow(
      IconData icon,
      String title,
      bool value,
      void Function(PackageStrikePolicy p, bool v) apply, {
      String? subtitle,
    }) => GroupRow(
      icon: icon,
      title: title,
      subtitle: subtitle,
      trailing: LockinSwitch(
        value: value,
        onChanged: (v) => onMutate((p) => apply(p, v)),
      ),
    );
    return LockinGroup(
      children: [
        GroupRow(
          icon: Icons.gavel_outlined,
          tone: strike.enabled ? LockinTone.accent : LockinTone.neutral,
          title: 'Suspend after repeated blocks',
          subtitle: strike.enabled
              ? '$strikes ${strikes == 1 ? 'strike' : 'strikes'} in ${_durationLabel(strike.windowMinutes, 'Usage day')} → ${_durationLabel(strike.suspendMinutes, 'Rest of day')}'
              : 'Off. Turn on to suspend apps after repeated blocks.',
          trailing: LockinSwitch(
            value: strike.enabled,
            onChanged: (val) => onMutate((p) => p.enabled = val),
          ),
        ),
        if (strike.enabled) ...[
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
            child: Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        'Strikes before suspension',
                        style: LockinType.title(palette).copyWith(fontSize: 15),
                      ),
                      Text(
                        '$strikes ${strikes == 1 ? 'strike' : 'strikes'}',
                        style: LockinType.small(palette),
                      ),
                    ],
                  ),
                ),
                IconButton(
                  tooltip: 'Fewer strikes',
                  onPressed: strikes > 1
                      ? () => onMutate((p) => p.maxStrikes = strikes - 1)
                      : null,
                  icon: const Icon(Icons.remove_circle_outline),
                ),
                Text(
                  '$strikes',
                  style: LockinType.title(palette).copyWith(fontSize: 16),
                ),
                IconButton(
                  tooltip: 'More strikes',
                  onPressed: strikes < 20
                      ? () => onMutate((p) => p.maxStrikes = strikes + 1)
                      : null,
                  icon: const Icon(Icons.add_circle_outline),
                ),
              ],
            ),
          ),
          GroupRow(
            icon: Icons.schedule_outlined,
            title: 'Counting window',
            value: _durationLabel(strike.windowMinutes, 'Usage day'),
            chevron: true,
            onTap: onPickWindow,
          ),
          GroupRow(
            icon: Icons.timer_outlined,
            title: 'Suspension duration',
            value: _durationLabel(strike.suspendMinutes, 'Rest of day'),
            chevron: true,
            onTap: onPickDuration,
          ),
          toggleRow(
            Icons.visibility_outlined,
            'Count screen ML blocks',
            strike.countScreenBlocks,
            (p, v) => p.countScreenBlocks = v,
          ),
          toggleRow(
            Icons.text_fields_outlined,
            'Count keyword blocks',
            strike.countKeywordBlocks,
            (p, v) => p.countKeywordBlocks = v,
          ),
          toggleRow(
            Icons.rule_outlined,
            'Count rule blocks',
            strike.countRuleBlocks,
            (p, v) => p.countRuleBlocks = v,
          ),
          toggleRow(
            Icons.pause_circle_outline,
            'OS package suspension',
            strike.osSuspend,
            (p, v) => p.osSuspend = v,
            subtitle: 'Suspend at the Android OS level via Device Owner',
          ),
        ],
      ],
    );
  }
}

String _durationLabel(int minutes, String zeroLabel) => switch (minutes) {
  <= 0 => zeroLabel,
  < 60 => '$minutes min',
  60 => '1 hour',
  1440 => '24 hours',
  _ when minutes % 60 == 0 => '${minutes ~/ 60} hours',
  _ => '$minutes min',
};
