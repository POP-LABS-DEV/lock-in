/// Why the request stopped, independent of the packet's protocol or destination.
enum BlockedRequestCause {
  policy('Policy', 'Policy block'),
  network('Network', 'Network interruption'),
  inspection('Inspection', 'Inspection failed');

  const BlockedRequestCause(this.filter, this.label);

  final String filter;
  final String label;
}
