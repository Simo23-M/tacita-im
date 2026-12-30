import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'file_view.dart';
import 'model.dart';
import 'reactions.dart';
import 'readable_text.dart';
import 'rust/api.dart';
import 'screens/forward.dart';
import 'system.dart';

/// What is chosen in the menu of a message.
sealed class _Choice {
  const _Choice();
}

class _Emoji extends _Choice {
  const _Emoji(this.emoji);

  /// Null is another one, still to be chosen.
  final String? emoji;
}

class _Do extends _Choice {
  const _Do(this.action);

  final Future<void> Function() action;
}

/// What can be done with the messages of a chat.
class MessageActions {
  const MessageActions({
    required this.chat,
    required this.open,
    required this.onAnswer,
    required this.onEdit,
  });

  final String chat;

  /// Whether something can be sent now.
  final bool open;
  final void Function(ChatMessage) onAnswer;
  final void Function(ChatMessage) onEdit;

  /// The others know this message, and can be told something about it.
  bool _shared(ChatMessage message) => open && message.known;

  /// Only texts, and what is written with those files that have a place for it.
  bool _canEdit(ChatMessage message) =>
      message.outgoing &&
      _shared(message) &&
      _isBefore(message.editableUntil) &&
      // Those who have voted have answered the question as it was.
      message.poll == null &&
      switch (message.file) {
        null => message.text.isNotEmpty,
        ChatFile(once: _?) => false,
        ChatFile(:final kind) => switch (kind) {
          FileKind.photo ||
          FileKind.animation ||
          FileKind.video ||
          FileKind.document => true,
          FileKind.sticker || FileKind.voice || FileKind.videoNote => false,
        },
      };

  bool _isBefore(int? seconds) =>
      seconds != null && DateTime.now().millisecondsSinceEpoch < seconds * 1000;

  /// Also where nothing can be sent any more: it goes elsewhere.
  bool _canForward(ChatMessage message) =>
      message.known &&
      message.poll == null &&
      switch (message.file) {
        null => message.text.isNotEmpty,
        ChatFile(once: _?) => false,
        ChatFile(:final state) =>
          state == FileState.here || state == FileState.sending,
      };

  VoidCallback? answer(ChatMessage message) =>
      _shared(message) ? () => onAnswer(message) : null;

  void Function(String)? react(BuildContext context, ChatMessage message) =>
      _shared(message)
      ? (emoji) => unawaited(_react(context, message, emoji))
      : null;

  Future<void> _react(
    BuildContext context,
    ChatMessage message,
    String emoji,
  ) => _change(
    context,
    (tacita) => tacita.react(chat: chat, message: message.number, emoji: emoji),
  );

  Future<void> Function(List<int>)? vote(
    BuildContext context,
    ChatMessage message,
  ) => _shared(message)
      ? (choices) => _change(
          context,
          (tacita) => tacita.vote(
            chat: chat,
            message: message.number,
            choices: choices,
          ),
        )
      : null;

  Future<void> _change(
    BuildContext context,
    Future<void> Function(Tacita tacita) change,
  ) async {
    final model = ModelScope.read(context);
    if (await attempt(context, () => change(model.tacita))) {
      await model.reload();
    }
  }

  /// Shows the menu at a point of the screen.
  Future<void> show(
    BuildContext context,
    ChatMessage message,
    Offset at,
  ) async {
    final strings = Strings.of(context);
    final overlay =
        Navigator.of(context).overlay!.context.findRenderObject()! as RenderBox;
    final place = overlay.globalToLocal(at) & Size.zero;
    final text = message.text;
    PopupMenuEntry<_Choice> item(
      IconData icon,
      String label,
      Future<void> Function() action,
    ) => PopupMenuItem(
      value: _Do(action),
      child: Row(
        spacing: 12,
        children: [
          Icon(icon, size: 20),
          Flexible(child: Text(label)),
        ],
      ),
    );
    final chosen = await showMenu<_Choice>(
      context: context,
      position: RelativeRect.fromRect(place, Offset.zero & overlay.size),
      constraints: const BoxConstraints(minWidth: 200, maxWidth: 320),
      items: [
        if (_shared(message)) ...[
          _EmojiRow(
            message.reactions
                .where((reaction) => reaction.yours)
                .firstOrNull
                ?.emoji,
          ),
          item(Icons.reply, strings.reply, () async => onAnswer(message)),
        ],
        if (_canEdit(message))
          item(Icons.edit_outlined, strings.edit, () async => onEdit(message)),
        if (_canForward(message))
          item(
            Icons.shortcut,
            strings.forward,
            () => _forward(context, message),
          ),
        if (text.isNotEmpty) ...[
          item(Icons.copy, strings.copy, () => _copy(context, text)),
          // Elsewhere it is selected where it is.
          if (!isDesktop)
            item(
              Icons.text_fields,
              strings.selectText,
              () => _select(context, text),
            ),
        ],
        item(
          Icons.delete_outline,
          strings.delete,
          () => _delete(context, message),
        ),
      ],
    );
    if (!context.mounted) return;
    switch (chosen) {
      case null:
        return;
      case _Do(:final action):
        await action();
      case _Emoji(:final emoji):
        final chosen = emoji ?? await chooseEmoji(context);
        if (chosen != null && context.mounted) {
          await _react(context, message, chosen);
        }
    }
  }

  Future<void> _forward(BuildContext context, ChatMessage message) async {
    final messenger = ScaffoldMessenger.of(context);
    final done = Strings.of(context).forwardDone;
    final sent = await Navigator.of(context)
        .push(MaterialPageRoute<bool>(builder: (_) => ForwardScreen(message)));
    if (sent ?? false) messenger.showSnackBar(SnackBar(content: Text(done)));
  }

  Future<void> _copy(BuildContext context, String text) async {
    final messenger = ScaffoldMessenger.of(context);
    final copied = Strings.of(context).textCopied;
    await Clipboard.setData(ClipboardData(text: text));
    messenger
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(copied)));
  }

  Future<void> _select(BuildContext context, String text) => showDialog<void>(
    context: context,
    builder: (context) => AlertDialog(
      scrollable: true,
      content: ReadableText(text, style: const TextStyle(fontSize: 16)),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: Text(Strings.of(context).close),
        ),
      ],
    ),
  );

  Future<void> _delete(BuildContext context, ChatMessage message) async {
    final strings = Strings.of(context);
    // Nobody else has it yet, and nobody will.
    final unsent = message.outgoing && message.waiting;
    final forAll = message.outgoing && !unsent && _shared(message);
    final everywhere = await showDialog<bool>(
      context: context,
      builder: (context) {
        final style = TextButton.styleFrom(
          foregroundColor: Theme.of(context).colorScheme.error,
        );
        return AlertDialog(
          title: Text(strings.deleteMessage),
          scrollable: true,
          content: Text(switch (message) {
            _ when unsent => strings.deleteUnsentBody,
            _ when forAll => strings.deleteForAllBody,
            _ => strings.deleteForMeBody,
          }),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(context),
              child: Text(strings.cancel),
            ),
            if (!unsent)
              TextButton(
                style: style,
                onPressed: () => Navigator.pop(context, false),
                child: Text(strings.deleteForMe),
              ),
            if (forAll || unsent)
              TextButton(
                style: style,
                onPressed: () => Navigator.pop(context, true),
                child: Text(unsent ? strings.delete : strings.deleteForAll),
              ),
          ],
        );
      },
    );
    if (everywhere == null || !context.mounted) return;
    await _change(
      context,
      (tacita) => tacita.deleteMessage(
        chat: chat,
        message: message.number,
        everywhere: everywhere,
      ),
    );
  }
}

class _EmojiRow extends PopupMenuEntry<_Choice> {
  const _EmojiRow(this.yours);

  /// The one already there.
  final String? yours;

  @override
  double get height => 56;

  @override
  bool represents(_Choice? value) => false;

  @override
  State<_EmojiRow> createState() => _EmojiRowState();
}

class _EmojiRowState extends State<_EmojiRow> {
  void _choose(String? emoji) => Navigator.pop(context, _Emoji(emoji));

  @override
  Widget build(BuildContext context) {
    final yours = widget.yours;
    return Padding(
      padding: const EdgeInsets.fromLTRB(8, 0, 8, 8),
      child: FittedBox(
        fit: BoxFit.scaleDown,
        child: Row(
          children: [
            for (final emoji in [
              ...quickEmoji,
              if (yours != null && !quickEmoji.contains(yours)) yours,
            ])
              EmojiButton(
                emoji,
                chosen: emoji == yours,
                onTap: () => _choose(emoji == yours ? '' : emoji),
              ),
            IconButton(
              tooltip: Strings.of(context).reactMore,
              icon: const Icon(Icons.add),
              onPressed: () => _choose(null),
            ),
          ],
        ),
      ),
    );
  }
}
