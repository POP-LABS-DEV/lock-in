/// One row on the alarms list.
class AlarmRow {
  const AlarmRow({
    required this.id,
    required this.title,
    required this.detail,
    this.enabled = true,
  });

  final String id;
  final String title;
  final String detail;
  final bool enabled;
}
