import 'dart:async';

import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'file_view.dart';
import 'model.dart';
import 'rust/api.dart';
import 'theme.dart';

/// Any time after this is the same as always.
final _always = DateTime(9000);

extension Muting on ChatSummary {
  /// Until when nothing is said of what arrives, if that is so now.
  DateTime? get muted {
    final until = mutedUntil;
    if (until == null) return null;
    final time = DateTime.fromMillisecondsSinceEpoch(until * 1000);
    return time.isAfter(DateTime.now()) ? time : null;
  }
}

String describeMuted(ChatSummary chat, Strings strings) => switch (chat.muted) {
  null => strings.muteOff,
  final until when until.isAfter(_always) => strings.muteAlways,
  final until => strings.muteUntil(
    DateFormat.MMMEd(strings.localeName).add_Hm().format(until),
  ),
};

/// For how long not to tell of what arrives in a chat. Calls ring all the same.
class MuteTile extends StatelessWidget {
  const MuteTile(this.chat, {super.key});

  final ChatSummary chat;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return ListTile(
      contentPadding: EdgeInsets.zero,
      leading: Icon(
        chat.muted == null
            ? Icons.notifications_none
            : Icons.notifications_off_outlined,
      ),
      title: Text(strings.muteTitle),
      subtitle: Text(
        describeMuted(chat, strings),
        style: TextStyle(color: Palette.of(context).muted),
      ),
      onTap: () => unawaited(muteChat(context, chat)),
    );
  }
}

/// Asks for how long, or starts to tell again.
Future<void> muteChat(BuildContext context, ChatSummary chat) async {
  final model = ModelScope.read(context);
  final strings = Strings.of(context);
  final now = DateTime.now();
  final chosen = await showDialog<(DateTime?,)>(
    context: context,
    builder: (context) => SimpleDialog(
      title: Text(strings.muteTitle),
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(24, 0, 24, 8),
          child: Text(
            strings.muteBody,
            style: TextStyle(color: Palette.of(context).muted),
          ),
        ),
        for (final (label, until) in [
          if (chat.muted != null) (strings.muteOff, null),
          (strings.muteHours(8), now.add(const Duration(hours: 8))),
          (strings.muteWeek, now.add(const Duration(days: 7))),
          (strings.muteAlways, DateTime(9999)),
        ])
          SimpleDialogOption(
            onPressed: () => Navigator.pop(context, (until,)),
            child: Text(label),
          ),
      ],
    ),
  );
  if (chosen == null || !context.mounted) return;
  final until = chosen.$1;
  final done = await attempt(
    context,
    () => model.tacita.mute(
      chat: chat.id,
      until: until == null ? null : until.millisecondsSinceEpoch ~/ 1000,
    ),
  );
  if (done) await model.reload();
}
