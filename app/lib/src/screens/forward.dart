import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../avatar.dart';
import '../model.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'chats.dart';
import 'new_chat.dart';

/// Chooses the chats where a message goes again. Closes with whether it was sent.
class ForwardScreen extends StatefulWidget {
  const ForwardScreen(this.message, {super.key});

  final ChatMessage message;

  @override
  State<ForwardScreen> createState() => _ForwardScreenState();
}

class _ForwardScreenState extends State<ForwardScreen> with Submitting {
  final _chosen = <String>{};

  Future<void> _send() => submit((model) async {
    await model.tacita.forward(
      message: widget.message.number,
      chats: [..._chosen],
    );
    await model.reload();
    if (mounted) Navigator.of(context).pop(true);
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final model = ModelScope.of(context);
    final chats = [
      for (final chat in model.chats ?? const <ChatSummary>[])
        if (chat.state == ChatState.ready && !chat.mustWait) chat,
    ];
    return Scaffold(
      appBar: AppBar(title: Text(strings.forwardTo)),
      body: SafeArea(
        child: Column(
          children: [
            Expanded(
              child: ListView(
                children: [
                  Padding(
                    padding: const EdgeInsets.fromLTRB(24, 8, 24, 8),
                    child: Text(
                      strings.forwardBody,
                      style: TextStyle(color: Palette.of(context).muted),
                    ),
                  ),
                  for (final chat in chats)
                    CheckboxListTile(
                      contentPadding: const EdgeInsets.symmetric(
                        horizontal: 24,
                      ),
                      secondary: Avatar.of(chat, model.tacita),
                      title: Text(chatName(chat, strings)),
                      value: _chosen.contains(chat.id),
                      onChanged: (chosen) => setState(
                        () => chosen!
                            ? _chosen.add(chat.id)
                            : _chosen.remove(chat.id),
                      ),
                    ),
                ],
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(24, 0, 24, 16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  problemText,
                  const SizedBox(height: 8),
                  FilledButton(
                    onPressed: busy || _chosen.isEmpty ? null : _send,
                    child: Text(strings.forward),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
