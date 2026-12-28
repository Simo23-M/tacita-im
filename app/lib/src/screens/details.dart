import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../badge.dart';
import '../layout.dart';
import '../model.dart';
import '../readable_text.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'chats.dart';
import 'compare.dart';
import 'name_editor.dart';

/// The names of a chat and the codes that prove who is on the other side.
class DetailsScreen extends StatefulWidget {
  const DetailsScreen({required this.id, super.key});

  final String id;

  @override
  State<DetailsScreen> createState() => _DetailsScreenState();
}

class _DetailsScreenState extends State<DetailsScreen> {
  Future<SafetyCodes?>? _codes;

  /// Why the chat could not be deleted.
  Object? _problem;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final model = ModelScope.of(context);
    // Just deleted: this screen is on its way out.
    if (_codes != null && model.chat(widget.id) == null) return;
    // Again at every change: the other person may join while this is open.
    _codes = model.tacita.codes(chat: widget.id);
  }

  Future<void> _verify(bool verified) async {
    final model = ModelScope.of(context);
    try {
      await model.tacita.setVerified(chat: widget.id, verified: verified);
      await model.reload();
    } catch (error) {
      if (mounted) setState(() => _problem = error);
    }
  }

  Future<void> _delete(ChatState? state) async {
    final model = ModelScope.of(context);
    final strings = Strings.of(context);
    final navigator = Navigator.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(_deleteLabel(state, strings)),
        content: Text(switch (state) {
          ChatState.invited => strings.deleteInviteBody,
          ChatState.asked => strings.deleteRequestBody,
          ChatState.closed => strings.deleteClosedBody,
          _ => strings.deleteChatBody,
        }),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(context).pop(false),
            child: Text(strings.cancel),
          ),
          TextButton(
            onPressed: () => Navigator.of(context).pop(true),
            style: TextButton.styleFrom(
              foregroundColor: Theme.of(context).colorScheme.error,
            ),
            child: Text(strings.delete),
          ),
        ],
      ),
    );
    if (confirmed != true || !mounted) return;
    try {
      await model.delete(widget.id);
      navigator.popUntil((route) => route.isFirst);
    } catch (error) {
      if (mounted) setState(() => _problem = error);
    }
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final model = ModelScope.of(context);
    final chat = model.chat(widget.id);
    final state = chat?.state;
    final theirName = chat?.theirName ?? '';
    final error = Theme.of(context).colorScheme.error;
    final muted = Palette.of(context).muted;
    final heading = Theme.of(context).textTheme.titleMedium;
    return Scaffold(
      appBar: AppBar(title: Text(strings.details)),
      body: SafeArea(
        child: PageList(
          children: [
            NameEditor(
              label: strings.nameLabel,
              help: theirName.isEmpty
                  ? strings.nameHelp
                  : strings.nameHelpIntroduced(theirName),
              hint: theirName,
              initial: chat?.name ?? '',
              save: (name) => model.tacita.rename(chat: widget.id, name: name),
            ),
            const SizedBox(height: 32),
            NameEditor(
              label: strings.yourNameLabel,
              help: strings.yourNameHelp,
              initial: chat?.yourName ?? '',
              save: (name) =>
                  model.tacita.introduce(chat: widget.id, yourName: name),
            ),
            const SizedBox(height: 32),
            if (chat?.company case final company?) ...[
              Text(strings.company, style: heading),
              const SizedBox(height: 8),
              // All of it, however long: the end says who owns it.
              Text(
                company.domain,
                style: const TextStyle(fontWeight: FontWeight.w600),
              ),
              const SizedBox(height: 4),
              Text(
                company.proven
                    ? strings.companyProven
                    : strings.companyNotProven,
                style: TextStyle(color: muted),
              ),
              const SizedBox(height: 8),
              Text(strings.companyLimits, style: TextStyle(color: muted)),
              const SizedBox(height: 32),
            ],
            Text(strings.codesTitle, style: heading),
            const SizedBox(height: 8),
            FutureBuilder(
              future: _codes,
              builder: (context, snapshot) {
                final codes = snapshot.data;
                if (snapshot.hasError) {
                  return Text(explain(snapshot.error!, strings));
                }
                if (codes == null) {
                  return Text(
                    strings.codesLater,
                    style: TextStyle(color: muted),
                  );
                }
                return Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(strings.codesBody, style: TextStyle(color: muted)),
                    const SizedBox(height: 24),
                    _Code(strings.codeYours, codes.yours),
                    const SizedBox(height: 16),
                    _Code(strings.codeTheirs, codes.theirs),
                    if (chat != null && chat.company == null) ...[
                      const SizedBox(height: 16),
                      OutlinedButton(
                        onPressed: () => unawaited(
                          Navigator.of(context).push(
                            MaterialPageRoute<void>(
                              builder: (_) => CompareScreen(id: widget.id),
                            ),
                          ),
                        ),
                        child: Text(strings.compareWithCamera),
                      ),
                      const SizedBox(height: 8),
                      SwitchListTile(
                        contentPadding: EdgeInsets.zero,
                        title: Row(
                          children: [
                            Flexible(child: Text(strings.verified)),
                            if (chat.verified) const VerifiedBadge(),
                          ],
                        ),
                        subtitle: Text(
                          strings.verifiedHelp,
                          style: TextStyle(color: muted),
                        ),
                        value: chat.verified,
                        onChanged: (on) => unawaited(_verify(on)),
                      ),
                    ],
                  ],
                );
              },
            ),
            const SizedBox(height: 40),
            if (chat != null && state == ChatState.ready) ...[
              OutlinedButton(
                onPressed: () => unawaited(blockChat(context, chat)),
                child: Text(strings.block),
              ),
              const SizedBox(height: 12),
            ],
            OutlinedButton(
              onPressed: () => unawaited(_delete(state)),
              style: OutlinedButton.styleFrom(foregroundColor: error),
              child: Text(_deleteLabel(state, strings)),
            ),
            if (_problem case final problem?)
              Padding(
                padding: const EdgeInsets.only(top: 12),
                child: Semantics(
                  liveRegion: true,
                  child: Text(
                    explain(problem, strings),
                    style: TextStyle(color: error),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// Asks for confirmation first: only a new invite can undo it.
Future<void> blockChat(BuildContext context, ChatSummary chat) async {
  final model = ModelScope.read(context);
  final strings = Strings.of(context);
  final messenger = ScaffoldMessenger.of(context);
  final confirmed = await showDialog<bool>(
    context: context,
    builder: (context) => AlertDialog(
      title: Text(strings.blockTitle(chatName(chat, strings))),
      content: Text(strings.blockBody),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(false),
          child: Text(strings.cancel),
        ),
        TextButton(
          onPressed: () => Navigator.of(context).pop(true),
          style: TextButton.styleFrom(
            foregroundColor: Theme.of(context).colorScheme.error,
          ),
          child: Text(strings.block),
        ),
      ],
    ),
  );
  if (confirmed != true) return;
  try {
    await model.tacita.block(chat: chat.id);
    await model.reload();
  } catch (error) {
    messenger.showSnackBar(SnackBar(content: Text(explain(error, strings))));
  }
}

String _deleteLabel(ChatState? state, Strings strings) => switch (state) {
  ChatState.invited => strings.deleteInvite,
  ChatState.asked => strings.deleteRequest,
  _ => strings.deleteChat,
};

class _Code extends StatelessWidget {
  const _Code(this.label, this.code);

  final String label;
  final String code;

  @override
  Widget build(BuildContext context) {
    final groups = code.split(' ');
    // Two rows of four, easy to read aloud.
    final rows = [groups.take(4).join('  '), groups.skip(4).join('  ')];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(label, style: const TextStyle(fontWeight: FontWeight.w600)),
        const SizedBox(height: 8),
        Container(
          width: double.infinity,
          padding: const EdgeInsets.all(16),
          decoration: BoxDecoration(
            color: Palette.of(context).received,
            borderRadius: BorderRadius.circular(12),
          ),
          child: FittedBox(
            fit: BoxFit.scaleDown,
            alignment: AlignmentDirectional.centerStart,
            child: ReadableText(
              rows.join('\n'),
              style: const TextStyle(
                fontFamily: 'monospace',
                fontSize: 17,
                height: 1.6,
              ),
            ),
          ),
        ),
      ],
    );
  }
}
