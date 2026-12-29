import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

/// The phone starts a new conversation in a bottom sheet.
Widget buildRuleAssistantPhone() => const _RuleAssistantPreview(desktop: false);

/// The desktop shows a proposal in a sidebar beside the editor.
Widget buildRuleAssistantDesktop() =>
    const _RuleAssistantPreview(desktop: true);

const _initialRule = BasicRuleModel(
  id: 'youtube-daily-limit',
  title: 'YouTube Daily Limit',
  targets: [
    BasicTargetItem(
      id: 'com.google.android.youtube',
      label: 'YouTube',
      badgeColor: 0xFFFF0033,
    ),
  ],
  whenKind: BasicWhenKind.limit,
);

const _request = RuleAssistantMessage(
  text: 'Change my YouTube limit to 20 minutes and include the website.',
  fromUser: true,
);
const _reply = RuleAssistantMessage(
  text:
      'I can make the daily limit 20 minutes and count time on both the '
      'YouTube app and youtube.com toward it. The block action stays the same.',
  fromUser: false,
);
const _changes = [
  'Reduce the daily limit from 30 to 20 minutes.',
  'Add youtube.com and count its usage toward the same limit.',
];

class _RuleAssistantPreview extends StatefulWidget {
  const _RuleAssistantPreview({required this.desktop});

  final bool desktop;

  @override
  State<_RuleAssistantPreview> createState() => _RuleAssistantPreviewState();
}

class _RuleAssistantPreviewState extends State<_RuleAssistantPreview> {
  BasicRuleModel _rule = _initialRule;
  late List<RuleAssistantMessage> _messages = widget.desktop
      ? const [_request, _reply]
      : const [];
  late bool _showProposal = widget.desktop;
  bool _open = true;

  void _send(String text) {
    setState(() {
      _messages = [
        ..._messages,
        RuleAssistantMessage(text: text, fromUser: true),
        const RuleAssistantMessage(
          text: 'This gallery uses a sample proposal for the YouTube rule.',
          fromUser: false,
        ),
      ];
      _showProposal = true;
    });
  }

  void _apply() {
    setState(() {
      _rule = _initialRule.copyWith(
        limitMinutes: 20,
        targets: [
          ..._initialRule.targets,
          const BasicTargetItem(
            id: 'youtube.com',
            label: 'youtube.com',
            kind: 'host',
          ),
        ],
      );
      _showProposal = false;
      _open = false;
    });
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final panel = RuleAssistantPanel(
      messages: _messages,
      changes: _showProposal ? _changes : const [],
      onSend: _send,
      onSimulate: _simulate,
      onApply: _apply,
      onDismiss: () => setState(() => _showProposal = false),
      onClose: () => setState(() => _open = false),
    );
    final editor = BasicRuleEditorScreen(
      initialModel: _rule,
      onBack: () {},
      onSave: (_) {},
      onSimulate: (_) => _simulate(),
      onAskAi: (_) => setState(() => _open = true),
      onSwitchToAdvanced: (_) {},
    );
    if (widget.desktop) {
      return LayoutBuilder(
        builder: (context, constraints) {
          if (constraints.maxWidth < 900) {
            return _phoneFrame(context, editor, panel);
          }
          return Row(
            children: [
              Expanded(child: editor),
              if (_open) ...[
                VerticalDivider(color: palette.line, width: 1),
                SizedBox(width: 392, child: panel),
              ],
            ],
          );
        },
      );
    }
    return _phoneFrame(context, editor, panel);
  }

  Widget _phoneFrame(BuildContext context, Widget editor, Widget panel) {
    return Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 390, maxHeight: 844),
        child: LayoutBuilder(
          builder: (context, constraints) => MediaQuery(
            data: MediaQuery.of(context).copyWith(size: constraints.biggest),
            child: Scaffold(
              body: Stack(
                fit: StackFit.expand,
                children: [
                  ExcludeFocus(excluding: _open, child: editor),
                  if (_open) ...[
                    const ColoredBox(color: Color(0x99000000)),
                    Align(
                      alignment: Alignment.bottomCenter,
                      child: FractionallySizedBox(
                        widthFactor: 1,
                        heightFactor: 0.79,
                        child: ClipRRect(
                          borderRadius: const BorderRadius.vertical(
                            top: Radius.circular(24),
                          ),
                          child: panel,
                        ),
                      ),
                    ),
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  void _simulate() {
    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      builder: (context) => FractionallySizedBox(
        heightFactor: 0.78,
        child: SimulateImpactSheet(
          data: const SimulateImpactData.unavailable(
            ruleTitle: 'YouTube Daily Limit',
            reason: 'The gallery does not have usage history to replay.',
          ),
          onClose: () => Navigator.pop(context),
        ),
      ),
    );
  }
}
