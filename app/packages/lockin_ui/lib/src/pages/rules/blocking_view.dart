import 'package:lockin_proto/lockin_proto.dart';

/// Switches and labels for the blocking defaults screen.
class BlockingView {
  const BlockingView({
    this.pause = true,
    this.buddy = true,
    this.holdInstalls = false,
    this.stopMedia = false,
    this.action = 'Block at launch',
    this.pauseLength = '15 seconds',
    this.reset = 'Midnight',
    this.warn = '5 min left',
    this.neverLimited = '9 apps',
    this.neverLimitedDetail = 'Phone, Messages, Maps, Clock',
    this.waiting = '2 apps',
    this.buddyTitle = 'Tell buddy on a breach',
    this.buddySubtitle = 'Your buddy gets a notice',
    this.pauseSubtitle = 'A short wait before the app opens',
    this.holdSubtitle = 'Blocks Play Store, sideload, and adb installs for other apps. Lock-In updates still work. Off by default.',
    this.note = 'Rules you already made keep their own settings.',
    this.actionId = 'launch',
    this.pauseSeconds = 15,
    this.allowHide = false,
    this.strikePolicy,
  });

  final bool pause;
  final bool buddy;
  final bool holdInstalls;
  final bool stopMedia;
  final String action;
  final String pauseLength;
  final String reset;
  final String warn;
  final String neverLimited;
  final String neverLimitedDetail;
  final String waiting;
  final String buddyTitle;
  final String buddySubtitle;
  final String pauseSubtitle;
  final String holdSubtitle;
  final String note;

  /// Stored action id: launch, close, hide, suspend, redirect, or notify.
  final String actionId;

  /// Delay before the action, in seconds.
  final int pauseSeconds;

  /// An installed extension can hide an app or a host.
  final bool allowHide;

  /// Global strike-escalation suspension policy.
  final PackageStrikePolicy? strikePolicy;
}
