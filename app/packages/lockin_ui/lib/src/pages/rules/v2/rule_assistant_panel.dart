import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../icon_badge.dart';
import '../../../lockin_button.dart';
import '../../../lockin_card.dart';
import '../../../lockin_pill.dart';
import '../../../lockin_text_field.dart';
import '../../../notice_banner.dart';
import '../../../type.dart';
import 'models/rule_assistant_message.dart';

/// Rule editor chat for a bounded-height sheet or sidebar.
///
/// The panel keeps the text being composed. Its host owns the conversation,
/// proposal, and all actions that change the rule.
class RuleAssistantPanel extends StatefulWidget {
  const RuleAssistantPanel({
    super.key,
    required this.onSend,
    this.messages = const [],
    this.changes = const [],
    this.proposedDsl,
    this.busy = false,
    this.error,
    this.onSimulate,
    this.onApply,
    this.onApplyAndEditCode,
    this.onDismiss,
    this.onClose,
  });

  final List<RuleAssistantMessage> messages;
  final List<String> changes;
  final String? proposedDsl;
  final bool busy;
  final String? error;
  final ValueChanged<String> onSend;
  final VoidCallback? onSimulate;
  final VoidCallback? onApply;
  final VoidCallback? onApplyAndEditCode;
  final VoidCallback? onDismiss;
  final VoidCallback? onClose;

  @override
  State<RuleAssistantPanel> createState() => _RuleAssistantPanelState();
}

class _RuleAssistantPanelState extends State<RuleAssistantPanel> {
  final _composer = TextEditingController();
  final _transcript = ScrollController(keepScrollOffset: false);

  @override
  void initState() {
    super.initState();
    if (widget.messages.isNotEmpty || widget.changes.isNotEmpty) {
      _scrollToLatest();
    }
  }

  @override
  void didUpdateWidget(RuleAssistantPanel oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (_transcript.hasClients &&
        _transcript.position.extentAfter < 72 &&
        (oldWidget.messages.length != widget.messages.length ||
            oldWidget.busy != widget.busy ||
            oldWidget.error != widget.error ||
            !listEquals(oldWidget.changes, widget.changes))) {
      _scrollToLatest();
    }
  }

  void _scrollToLatest() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && _transcript.hasClients) {
        _transcript.jumpTo(_transcript.position.maxScrollExtent);
      }
    });
  }

  void _send() {
    final text = _composer.text.trim();
    if (text.isEmpty || widget.busy) return;
    _composer.clear();
    widget.onSend(text);
    _scrollToLatest();
  }

  @override
  void dispose() {
    _composer.dispose();
    _transcript.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final error = widget.error;
    final conversation = SingleChildScrollView(
      controller: _transcript,
      padding: const EdgeInsets.all(LockinSpace.lg),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (widget.messages.isEmpty) _introduction(palette),
          for (final message in widget.messages)
            _MessageBubble(message: message),
          if (widget.changes.isNotEmpty)
            _Proposal(
              changes: widget.changes,
              proposedDsl: widget.proposedDsl,
              busy: widget.busy,
              onSimulate: widget.onSimulate,
              onApply: widget.onApply,
              onApplyAndEditCode: widget.onApplyAndEditCode,
              onDismiss: widget.onDismiss,
            ),
          if (widget.busy)
            Semantics(
              liveRegion: true,
              child: Padding(
                padding: const EdgeInsets.only(top: LockinSpace.md),
                child: Row(
                  children: [
                    SizedBox.square(
                      dimension: 14,
                      child: CircularProgressIndicator(
                        color: palette.accent,
                        strokeWidth: 2,
                      ),
                    ),
                    const SizedBox(width: LockinSpace.sm),
                    Expanded(
                      child: Text(
                        'Waiting for the assistant…',
                        style: LockinType.small(palette),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          if (error != null && error.trim().isNotEmpty)
            Semantics(
              liveRegion: true,
              child: Padding(
                padding: const EdgeInsets.only(top: LockinSpace.md),
                child: NoticeBanner(message: error, tone: NoticeTone.warning),
              ),
            ),
        ],
      ),
    );
    return Material(
      color: palette.background,
      child: LayoutBuilder(
        builder: (context, constraints) => Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _header(palette),
            const Divider(),
            Expanded(child: conversation),
            const Divider(),
            ConstrainedBox(
              constraints: BoxConstraints(
                maxHeight: constraints.maxHeight * 0.55,
              ),
              child: SingleChildScrollView(
                // Keep the composer reachable with the keyboard and large
                // text; the sharing notice is immediately above it.
                reverse: true,
                primary: false,
                child: _footer(palette),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _header(LockinPalette palette) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 10, 8, 10),
      child: Row(
        children: [
          const IconBadge(icon: Icons.auto_awesome_outlined, tinted: true),
          const SizedBox(width: LockinSpace.md),
          Expanded(
            child: Semantics(
              header: true,
              child: Text(
                'Rule Assistant',
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
                style: LockinType.title(palette).copyWith(fontSize: 18),
              ),
            ),
          ),
          if (widget.onClose != null)
            IconButton(
              tooltip: 'Close Rule Assistant',
              onPressed: widget.onClose,
              icon: const Icon(Icons.close_rounded),
            ),
        ],
      ),
    );
  }

  Widget _introduction(LockinPalette palette) {
    return LockinCard(
      glow: palette.accent,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text('Work on This Rule', style: LockinType.title(palette)),
          const SizedBox(height: LockinSpace.sm),
          Text(
            'Ask how this rule works, or describe a change. '
            'You can review any proposed edits before applying them.',
            style: LockinType.body(palette),
          ),
          const SizedBox(height: LockinSpace.lg),
          Text(
            '“When does this rule block?”\n'
            '“Change the limit to 20 minutes.”',
            style: LockinType.body(palette).copyWith(color: palette.text),
          ),
        ],
      ),
    );
  }

  Widget _footer(LockinPalette palette) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (widget.messages.every((message) => !message.fromUser)) ...[
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Icon(Icons.info_outline_rounded, size: 16, color: palette.info),
                const SizedBox(width: LockinSpace.sm),
                Expanded(
                  child: Text(
                    'Sending shares this rule’s context and your chat '
                    'with an online service.',
                    style: LockinType.small(palette),
                  ),
                ),
              ],
            ),
            const SizedBox(height: LockinSpace.md),
          ],
          Row(
            children: [
              Expanded(
                child: LockinTextField(
                  hint: 'Ask about this rule…',
                  label: 'Message',
                  controller: _composer,
                  minLines: 1,
                  maxLines: 1,
                  textInputAction: TextInputAction.send,
                  onSubmitted: (_) => _send(),
                ),
              ),
              const SizedBox(width: LockinSpace.sm),
              ValueListenableBuilder<TextEditingValue>(
                valueListenable: _composer,
                builder: (context, value, _) => LockinButton(
                  label: 'Send',
                  onPressed: !widget.busy && value.text.trim().isNotEmpty
                      ? _send
                      : null,
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _MessageBubble extends StatelessWidget {
  const _MessageBubble({required this.message});

  final RuleAssistantMessage message;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final fromUser = message.fromUser;
    return Align(
      alignment: fromUser
          ? AlignmentDirectional.centerEnd
          : AlignmentDirectional.centerStart,
      child: FractionallySizedBox(
        widthFactor: fromUser ? 0.88 : 1,
        child: Padding(
          padding: const EdgeInsets.only(bottom: LockinSpace.md),
          child: LockinCard(
            color: fromUser ? palette.tint(palette.accent, 0.10) : null,
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  fromUser ? 'You' : 'Assistant',
                  style: LockinType.small(
                    palette,
                  ).copyWith(color: fromUser ? palette.accent : palette.muted),
                ),
                const SizedBox(height: LockinSpace.xs),
                Text(
                  message.text,
                  style: LockinType.body(palette).copyWith(color: palette.text),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _Proposal extends StatefulWidget {
  const _Proposal({
    required this.changes,
    this.proposedDsl,
    required this.busy,
    this.onSimulate,
    this.onApply,
    this.onApplyAndEditCode,
    this.onDismiss,
  });

  final List<String> changes;
  final String? proposedDsl;
  final bool busy;
  final VoidCallback? onSimulate;
  final VoidCallback? onApply;
  final VoidCallback? onApplyAndEditCode;
  final VoidCallback? onDismiss;

  @override
  State<_Proposal> createState() => _ProposalState();
}

class _ProposalState extends State<_Proposal> {
  var _showCode = false;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final dsl = widget.proposedDsl?.trim() ?? '';
    return LockinCard(
      color: palette.tint(palette.accent, 0.06),
      sideBar: palette.accent,
      padding: const EdgeInsets.fromLTRB(18, 14, 14, 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Wrap(
            spacing: LockinSpace.sm,
            runSpacing: LockinSpace.xs,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              Text('Proposed Changes', style: LockinType.title(palette)),
              const LockinPill(label: 'Unsaved', tone: LockinTone.accent),
            ],
          ),
          const SizedBox(height: LockinSpace.sm),
          for (final change in widget.changes)
            Padding(
              padding: const EdgeInsets.only(bottom: LockinSpace.xs),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Icon(Icons.circle, size: 6, color: palette.accent),
                  const SizedBox(width: LockinSpace.sm),
                  Expanded(
                    child: Text(
                      change,
                      style: LockinType.body(palette)
                          .copyWith(color: palette.text),
                    ),
                  ),
                ],
              ),
            ),
          if (dsl.isNotEmpty) ...[
            const SizedBox(height: LockinSpace.xs),
            InkWell(
              key: const Key('assistant-toggle-dsl'),
              onTap: () => setState(() => _showCode = !_showCode),
              borderRadius: BorderRadius.circular(8),
              child: Padding(
                padding: const EdgeInsets.symmetric(vertical: 4),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Icon(
                      _showCode
                          ? Icons.expand_less_rounded
                          : Icons.code_rounded,
                      size: 16,
                      color: palette.accent,
                    ),
                    const SizedBox(width: 6),
                    Text(
                      _showCode ? 'Hide Flow Code' : 'Inspect Flow Code',
                      style: LockinType.small(palette).copyWith(
                        color: palette.accent,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ],
                ),
              ),
            ),
            if (_showCode) ...[
              const SizedBox(height: 6),
              Container(
                width: double.infinity,
                padding: const EdgeInsets.all(10),
                decoration: BoxDecoration(
                  color: palette.background,
                  borderRadius: BorderRadius.circular(10),
                  border: Border.all(color: palette.line),
                ),
                child: SelectableText(
                  dsl,
                  style: LockinType.small(palette).copyWith(
                    fontFamily: 'monospace',
                    fontSize: 12,
                    color: palette.text,
                    height: 1.45,
                  ),
                ),
              ),
            ],
          ],
          if (widget.onApply != null) ...[
            const SizedBox(height: LockinSpace.xs),
            Text(
              'Apply adds these changes to the editor without saving the rule.',
              style: LockinType.small(palette),
            ),
          ],
          if (widget.onApply != null ||
              widget.onSimulate != null ||
              widget.onDismiss != null) ...[
            const SizedBox(height: LockinSpace.md),
            Wrap(
              spacing: LockinSpace.sm,
              runSpacing: LockinSpace.sm,
              children: [
                if (widget.onApply != null)
                  LockinButton(
                    label: 'Apply to Draft',
                    onPressed: widget.busy ? null : widget.onApply,
                    compact: true,
                  ),
                if (widget.onApplyAndEditCode != null && dsl.isNotEmpty)
                  LockinButton(
                    key: const Key('assistant-edit-code'),
                    label: 'Edit Code',
                    icon: Icons.code_rounded,
                    onPressed: widget.busy ? null : widget.onApplyAndEditCode,
                    kind: LockinButtonKind.secondary,
                    compact: true,
                  ),
                if (widget.onSimulate != null)
                  LockinButton(
                    label: 'Simulate',
                    onPressed: widget.busy ? null : widget.onSimulate,
                    kind: LockinButtonKind.secondary,
                    compact: true,
                  ),
                if (widget.onDismiss != null)
                  LockinButton(
                    label: 'Dismiss',
                    onPressed: widget.busy ? null : widget.onDismiss,
                    kind: LockinButtonKind.quiet,
                    compact: true,
                  ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}
