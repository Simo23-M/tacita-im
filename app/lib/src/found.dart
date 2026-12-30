import 'dart:async';

import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'describe.dart';
import 'layout.dart';
import 'model.dart';
import 'problem.dart';
import 'rust/api.dart';
import 'screens/chats.dart';
import 'theme.dart';

/// The messages that contain a text, in one chat or in all. They are looked for on this
/// device, a moment after the last letter.
class FoundMessages extends StatefulWidget {
  const FoundMessages(this.text, {this.chat, super.key});

  final TextEditingController text;

  /// Null to look in all of them.
  final String? chat;

  @override
  State<FoundMessages> createState() => _FoundMessagesState();
}

class _FoundMessagesState extends State<FoundMessages> {
  Timer? _waiting;
  String _sought = '';

  /// Null before the first answer.
  List<FoundMessage>? _found;
  Object? _problem;

  @override
  void initState() {
    super.initState();
    widget.text.addListener(_written);
  }

  @override
  void dispose() {
    widget.text.removeListener(_written);
    _waiting?.cancel();
    super.dispose();
  }

  void _written() {
    final text = widget.text.text.trim();
    if (text == _sought) return;
    _sought = text;
    _waiting?.cancel();
    if (text.isEmpty) return setState(() => _found = _problem = null);
    _waiting = Timer(
      const Duration(milliseconds: 250),
      () => unawaited(_look(text)),
    );
  }

  Future<void> _look(String text) async {
    List<FoundMessage>? found;
    Object? problem;
    try {
      found = await ModelScope.read(context).tacita
          .findMessages(text: text, chat: widget.chat);
    } catch (error) {
      problem = error;
    }
    // Something else has been written in the meantime.
    if (!mounted || text != _sought) return;
    setState(() {
      _found = found;
      _problem = problem;
    });
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final model = ModelScope.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    if (_problem case final problem?) return Text(explain(problem, strings));
    final found = _found;
    if (found == null) return const SizedBox.shrink();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Semantics(
          liveRegion: true,
          child: Text(
            found.isEmpty ? strings.findNothing : strings.findMessages,
            style: found.isEmpty
                ? muted
                : const TextStyle(fontWeight: FontWeight.w600),
          ),
        ),
        for (final FoundMessage(:chat, :message) in found)
          _FoundRow(
            message,
            chat: chatName(model.chat(chat), strings),
            alone: widget.chat != null,
            onTap: () =>
                Navigator.of(context).openChat(chat, at: message.number),
          ),
      ],
    );
  }
}

class _FoundRow extends StatelessWidget {
  const _FoundRow(
    this.message, {
    required this.chat,
    required this.alone,
    required this.onTap,
  });

  final ChatMessage message;
  final String chat;

  /// All of them are of this chat, so there is no need to say it.
  final bool alone;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = Palette.of(context).muted;
    final time = DateTime.fromMillisecondsSinceEpoch(message.time * 1000);
    final text = describePreview(message, chat, strings).replaceAll('\n', ' ');
    return ListTile(
      contentPadding: EdgeInsets.zero,
      title: Row(
        children: [
          Expanded(
            child: Text(
              alone ? text : chat,
              maxLines: alone ? 3 : 1,
              overflow: TextOverflow.ellipsis,
            ),
          ),
          const SizedBox(width: 12),
          Text(
            DateFormat.yMMMd(strings.localeName).format(time),
            style: TextStyle(color: muted, fontSize: 13),
          ),
        ],
      ),
      subtitle: alone
          ? null
          : Text(
              text,
              maxLines: 3,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(color: muted),
            ),
      onTap: onTap,
    );
  }
}
