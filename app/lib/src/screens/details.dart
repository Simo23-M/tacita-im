import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../layout.dart';
import '../model.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../theme.dart';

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
            _NameEditor(
              label: strings.nameLabel,
              help: theirName.isEmpty
                  ? strings.nameHelp
                  : strings.nameHelpIntroduced(theirName),
              hint: theirName,
              initial: chat?.name ?? '',
              save: (name) => model.tacita.rename(chat: widget.id, name: name),
            ),
            const SizedBox(height: 32),
            _NameEditor(
              label: strings.yourNameLabel,
              help: strings.yourNameHelp,
              initial: chat?.yourName ?? '',
              save: (name) =>
                  model.tacita.introduce(chat: widget.id, yourName: name),
            ),
            const SizedBox(height: 32),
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
                  ],
                );
              },
            ),
            const SizedBox(height: 40),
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

String _deleteLabel(ChatState? state, Strings strings) =>
    state == ChatState.invited ? strings.deleteInvite : strings.deleteChat;

class _NameEditor extends StatefulWidget {
  const _NameEditor({
    required this.label,
    required this.help,
    required this.initial,
    required this.save,
    this.hint,
  });

  final String label;
  final String help;
  final String? hint;
  final String initial;
  final Future<void> Function(String) save;

  @override
  State<_NameEditor> createState() => _NameEditorState();
}

class _NameEditorState extends State<_NameEditor> {
  late final _name = TextEditingController(text: widget.initial);

  /// How the last saving went.
  String? _outcome;

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  Future<void> _save() async {
    final model = ModelScope.of(context);
    final strings = Strings.of(context);
    FocusScope.of(context).unfocus();
    String result;
    try {
      await widget.save(_name.text);
      await model.reload();
      result = strings.saved;
    } catch (error) {
      result = explain(error, strings);
    }
    if (mounted) setState(() => _outcome = result);
  }

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      Text(widget.label, style: Theme.of(context).textTheme.titleMedium),
      const SizedBox(height: 8),
      TextField(
        controller: _name,
        maxLength: 60,
        enableIMEPersonalizedLearning: false,
        textCapitalization: TextCapitalization.words,
        textInputAction: TextInputAction.done,
        onChanged: (_) => setState(() => _outcome = null),
        onSubmitted: (_) => unawaited(_save()),
        decoration: InputDecoration(
          hintText: widget.hint,
          helperText: _outcome ?? widget.help,
          helperMaxLines: 3,
          counterText: '',
          suffixIcon: IconButton(
            tooltip: Strings.of(context).save,
            icon: const Icon(Icons.check),
            onPressed: () => unawaited(_save()),
          ),
        ),
      ),
    ],
  );
}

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
            child: SelectableText(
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
