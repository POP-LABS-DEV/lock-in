import 'dart:async';

import 'package:flutter/material.dart';

import '../../lockin_button.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import 'context_draft.dart';
import 'editor/editor_layout.dart';
import 'editor/enforcement_badges_row.dart';
import 'editor/mode_toggle.dart';
import 'editor/preview_sheet.dart';
import 'editor/preview_strip.dart';
import 'editor/rule_editor_controller.dart';
import 'editor/rule_preview_view.dart';
import 'enforcement_badges.dart';
import 'nested_gate_cards.dart';
import 'pack_field.dart';
import 'rule_draft.dart';
import 'rule_signal.dart';
import 'rule_summary_card.dart';
import 'rule_target.dart';
import 'social_app_pack.dart';

export 'editor/rule_editor_controller.dart'
    show adultLineRefusal, adultLineText, adultLineTextNullable;
export 'enforcement_badges.dart';
export 'nested_gate_cards.dart';
export 'rule_summary_card.dart';
export 'rule_target_tile.dart';

class RuleEditorScreen extends StatefulWidget {
  const RuleEditorScreen({
    super.key,
    this.draft = const RuleDraft(),
    this.onBack,
    this.onAddApp,
    this.onSave,
    this.onPreview,
    this.onReplay,
    this.onUseForMinutes,
    this.previewLine,
    this.enforcementBadges,
    this.error,
    this.profiles = const {},
    this.visionPrecision,
    this.viceCategories = const [],
    this.packFields = const [],
    this.socialPacks = const [],
    this.hideKinds = const {},
    this.signalChoices = const [],
    this.whenEditable = true,
    this.nestedGate,
    this.heldAction,
    this.laterEditable = true,
    this.lockoutEditable = true,
    this.signalsStructural = true,
    this.lockedSignals = const {},
    this.contextPlaces = const [],
    this.contextNetworks = const [],
    this.contextBluetooth = const [],
    this.onManagePlaces,
    this.onPickNetwork,
    this.onPickBluetooth,
    this.onRequestHealthAccess,
    this.onOpenCalendar,
    this.onPickGoalTargets,
    this.onDelete,
    this.preview,
    this.onPreviewRequest,
    this.replayDays = const [],
  });

  final RuleDraft draft;

  /// Profile names by id. Empty hides the profile choice.
  final Map<String, String> profiles;

  /// Installed Adult screen check precision. Null hides the screen section.
  final String? visionPrecision;

  /// Detect catalog categories from the session bundle. Empty hides toggles.
  final List<ViceCategoryInfo> viceCategories;

  /// Extra selectors from enabled packs. App, host, and tile kinds stay out.
  final List<PackField> packFields;

  /// Enabled `social_app` extensions (such as Instagram) rendered with multi-surface controls.
  final List<SocialAppPackOption> socialPacks;

  /// Selector kinds an enabled hide-surface extension can match. `app` or `host`.
  final Set<String> hideKinds;

  /// Facts from installed extensions. Empty hides the add row.
  final List<RuleSignalChoice> signalChoices;

  /// False when the stored gate is nested or the When chips cannot show it.
  final bool whenEditable;

  /// A stored ALL of schedule plus quota. The schedule line is not a control.
  final NestedGateView? nestedGate;

  /// A stored action Launch and Close must not present as the current choice.
  final String? heldAction;

  /// False when the later-step chips cannot show the stored ladder.
  final bool laterEditable;

  /// False when no launch step can take the stay-blocked chips.
  final bool lockoutEditable;

  /// False when adding or removing a fact would drop part of the stored gate.
  final bool signalsStructural;

  /// `extensionId` and `signalId` for a fact row the section cannot edit.
  final Set<String> lockedSignals;

  final List<ContextPlaceOption> contextPlaces;
  final List<ContextNetworkOption> contextNetworks;
  final List<ContextBluetoothOption> contextBluetooth;
  final VoidCallback? onManagePlaces;
  final VoidCallback? onPickNetwork;
  final VoidCallback? onPickBluetooth;
  final VoidCallback? onRequestHealthAccess;
  final VoidCallback? onOpenCalendar;
  final Future<List<RuleTarget>?> Function(List<RuleTarget> current)?
  onPickGoalTargets;

  /// Confirmed delete. Null hides the button.
  final VoidCallback? onDelete;
  final VoidCallback? onBack;
  final Future<List<RuleTarget>?> Function(List<RuleTarget> current)? onAddApp;
  final void Function(RuleDraft draft)? onSave;
  final void Function(RuleDraft draft, String appId)? onPreview;

  /// Sends the draft as an incomplete replay. Null hides the control.
  final void Function(RuleDraft draft)? onReplay;

  /// App id, minutes, and an optional already-used amount. Null hides the fields.
  final void Function(
    RuleDraft draft,
    String appId,
    int minutes,
    int? alreadyUsedMinutes,
  )?
  onUseForMinutes;

  /// Enriched simulation result line (status, effects, wake-ups, diagnostics). Null hides the line.
  final String? previewLine;

  /// Enforcement path badges for web targets. Null hides the badges.
  final EnforcementBadges? enforcementBadges;

  final String? error;

  /// Live verdict model for the preview strip and sheet.
  final RulePreviewView? preview;

  /// Callback invoked by the preview sheet for Now, What if, and Replay tabs.
  final void Function(RuleDraft draft, PreviewRequest request)?
  onPreviewRequest;

  /// Available recent days for Replay inside the preview sheet.
  final List<DateTime> replayDays;

  @override
  State<RuleEditorScreen> createState() => _RuleEditorScreenState();
}

class _RuleEditorScreenState extends State<RuleEditorScreen> {
  late final RuleEditorController _controller;
  late final ValueNotifier<RulePreviewView?> _previewNotifier;

  @override
  void initState() {
    super.initState();
    _controller = RuleEditorController(widget);
    _previewNotifier = ValueNotifier(widget.preview);
  }

  @override
  void didUpdateWidget(RuleEditorScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    final previewChanged = !identical(oldWidget.preview, widget.preview);
    final replayChanged = oldWidget.replayDays != widget.replayDays;
    // Keep _screen current during this build. Defer notifies so ListenableBuilder
    // is not marked dirty while RuleEditPage is still building.
    _controller.replaceScreen(widget);
    if (!previewChanged && !replayChanged) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      if (previewChanged) _previewNotifier.value = widget.preview;
      _controller.notifyChanged();
    });
  }

  @override
  void dispose() {
    _previewNotifier.dispose();
    _controller.dispose();
    super.dispose();
  }

  void _openPreviewSheet(
    BuildContext context, {
    PreviewTab initialTab = PreviewTab.now,
  }) {
    final onRequest = widget.onPreviewRequest;
    if (onRequest != null) {
      if (initialTab == PreviewTab.whatIf) {
        final appId = _controller.targets.isEmpty
            ? ''
            : _controller.targets.first.id;
        if (appId.isNotEmpty) {
          onRequest(
            _controller.draft,
            PreviewWhatIfRequest(appId: appId, minutes: 15),
          );
        }
      } else if (widget.preview == null) {
        onRequest(_controller.draft, PreviewNowRequest(_controller.nowTarget));
      }
    }
    unawaited(
      showModalBottomSheet<void>(
        context: context,
        isScrollControlled: true,
        useSafeArea: true,
        builder: (sheetContext) => ListenableBuilder(
          listenable: _controller,
          builder: (context, _) => ValueListenableBuilder<RulePreviewView?>(
            valueListenable: _previewNotifier,
            builder: (context, previewView, _) => PreviewSheet(
              view: previewView,
              tab: initialTab,
              onRequest: (request) =>
                  widget.onPreviewRequest?.call(_controller.draft, request),
              replayDays: widget.replayDays,
              targets: _controller.targets,
            ),
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: _controller,
      builder: (context, _) {
        final draft = widget.draft;
        final error = widget.error;
        final preview = widget.previewLine;
        final save = _controller.addBlocked ? null : _controller.save;

        return LockinScaffold(
          title: draft.id.isEmpty ? 'New Rule' : 'Edit Rule',
          pill: draft.pill,
          onBack: widget.onBack,
          showAvatar: true,
          footer: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              PreviewStrip(
                view: widget.preview,
                showEmpty: widget.onPreviewRequest != null,
                onOpen: () => _openPreviewSheet(context),
                onOpenUseForMinutes: () =>
                    _openPreviewSheet(context, initialTab: PreviewTab.whatIf),
              ),
              SizedBox(
                width: double.infinity,
                child: LockinButton(label: 'Save rule', onPressed: save),
              ),
            ],
          ),
          body: LockinList(
            children: [
              if (error != null && error.isNotEmpty)
                NoticeBanner(tone: NoticeTone.warning, message: error),
              if (preview != null && preview.isNotEmpty)
                NoticeBanner(message: preview),
              if (widget.enforcementBadges != null)
                EnforcementBadgesRow(badges: widget.enforcementBadges!),
              EditorModeToggle(controller: _controller),
              RuleSummaryCard(
                summary: _controller.summary,
                profileLine: _controller.profileLine,
                titleController: _controller.titleController,
                defaultName: _controller.defaultName,
                onTitleChanged: (_) => _controller.notifyChanged(),
                descriptionController: _controller.descriptionController,
                customDescription: _controller.customDescription,
                onToggleCustomDescription: _controller.setCustomDescription,
                onDescriptionChanged: (_) => _controller.notifyChanged(),
              ),
              ...EditorLayout.buildItems(
                context,
                controller: _controller,
                screen: widget,
              ),
            ],
          ),
        );
      },
    );
  }
}
