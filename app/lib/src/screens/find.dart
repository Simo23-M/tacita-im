import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../found.dart';
import '../layout.dart';
import '../model.dart';
import '../rust/api.dart';
import 'chats.dart';

/// Looks for messages in one chat.
class FindScreen extends StatefulWidget {
  const FindScreen({required this.id, super.key});

  final String id;

  @override
  State<FindScreen> createState() => _FindScreenState();
}

class _FindScreenState extends State<FindScreen> {
  final _text = TextEditingController();

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final chat = ModelScope.of(context).chat(widget.id);
    return Scaffold(
      appBar: AppBar(title: Text(chatName(chat, strings))),
      body: SafeArea(
        child: PageList(
          children: [
            FindField(_text),
            const SizedBox(height: 24),
            FoundMessages(_text, chat: widget.id),
          ],
        ),
      ),
    );
  }
}

/// Where to write what one is looking for among the messages.
class FindField extends StatelessWidget {
  const FindField(this.text, {super.key});

  final TextEditingController text;

  @override
  Widget build(BuildContext context) => TextField(
    controller: text,
    autofocus: true,
    enableIMEPersonalizedLearning: false,
    textInputAction: TextInputAction.search,
    decoration: InputDecoration(
      hintText: Strings.of(context).findHint,
      prefixIcon: const Icon(Icons.search),
    ),
  );
}

/// Opens the search from the details of a chat.
class FindTile extends StatelessWidget {
  const FindTile(this.chat, {super.key});

  final ChatSummary chat;

  @override
  Widget build(BuildContext context) => ListTile(
    contentPadding: EdgeInsets.zero,
    leading: const Icon(Icons.search),
    title: Text(Strings.of(context).findHere),
    onTap: () => unawaited(
      Navigator.of(
        context,
      ).push(MaterialPageRoute<void>(builder: (_) => FindScreen(id: chat.id))),
    ),
  );
}
