import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../layout.dart';
import '../theme.dart';
import 'new_chat.dart';

/// Writes a question for a chat. Closes with whether it was sent.
class NewPollScreen extends StatefulWidget {
  const NewPollScreen({required this.chat, this.answers, super.key});

  final String chat;

  /// The message that it answers, if any.
  final int? answers;

  @override
  State<NewPollScreen> createState() => _NewPollScreenState();
}

class _NewPollScreenState extends State<NewPollScreen> with Submitting {
  // As in core/src/poll.rs.
  static const _maxOptions = 12;
  static const _maxOption = 100;
  static const _maxQuestion = 300;

  final _question = TextEditingController();

  /// The last one is empty while there is room, and what is empty is not sent.
  final _options = [TextEditingController(), TextEditingController()];
  bool _multiple = false;

  List<String> get _written => [
    for (final option in _options)
      if (option.text.trim() case final text when text.isNotEmpty) text,
  ];

  bool get _repeated => _written.toSet().length < _written.length;

  bool get _ready =>
      _question.text.trim().isNotEmpty && _written.length > 1 && !_repeated;

  @override
  void dispose() {
    _question.dispose();
    for (final option in _options) {
      option.dispose();
    }
    super.dispose();
  }

  void _changed(String _) => setState(() {
    if (_options.last.text.isNotEmpty && _options.length < _maxOptions) {
      _options.add(TextEditingController());
    }
  });

  Future<void> _send() => submit((model) async {
    await model.tacita.sendPoll(
      chat: widget.chat,
      question: _question.text,
      options: _written,
      multiple: _multiple,
      answers: widget.answers,
    );
    await model.reload();
    if (mounted) Navigator.of(context).pop(true);
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final colors = Theme.of(context).colorScheme;
    return Scaffold(
      appBar: AppBar(title: Text(strings.poll)),
      body: SafeArea(
        child: PageList(
          children: [
            Label(strings.pollQuestion),
            TextField(
              controller: _question,
              autofocus: true,
              enableIMEPersonalizedLearning: false,
              textCapitalization: TextCapitalization.sentences,
              minLines: 1,
              maxLines: 4,
              maxLength: _maxQuestion,
              buildCounter: _noCounter,
              onChanged: _changed,
            ),
            const SizedBox(height: 24),
            Label(strings.pollOptions),
            for (final (index, option) in _options.indexed)
              Padding(
                padding: const EdgeInsets.only(bottom: 8),
                child: TextField(
                  key: ObjectKey(option),
                  controller: option,
                  enableIMEPersonalizedLearning: false,
                  textCapitalization: TextCapitalization.sentences,
                  textInputAction: TextInputAction.next,
                  maxLength: _maxOption,
                  buildCounter: _noCounter,
                  decoration: InputDecoration(
                    hintText: strings.pollOptionHint(index + 1),
                  ),
                  onChanged: _changed,
                ),
              ),
            if (_repeated)
              Semantics(
                liveRegion: true,
                child: Text(
                  strings.pollRepeated,
                  style: TextStyle(color: colors.error),
                ),
              ),
            const SizedBox(height: 8),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: Text(strings.pollMultiple),
              value: _multiple,
              onChanged: (on) => setState(() => _multiple = on),
            ),
            const SizedBox(height: 8),
            Text(
              strings.pollOpen,
              style: TextStyle(color: Palette.of(context).muted),
            ),
            const SizedBox(height: 24),
            FilledButton(
              onPressed: busy || !_ready ? null : _send,
              child: Text(strings.send),
            ),
            problemText,
          ],
        ),
      ),
    );
  }

  Widget? _noCounter(
    BuildContext context, {
    required int currentLength,
    required int? maxLength,
    required bool isFocused,
  }) => null;
}
