import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../l10n/strings.dart';
import 'file_view.dart';
import 'model.dart';
import 'rust/api.dart';
import 'theme.dart';

/// How long messages can last, in seconds.
const _choices = [
  0,
  5 * 60,
  Duration.secondsPerHour,
  Duration.secondsPerDay,
  7 * Duration.secondsPerDay,
  28 * Duration.secondsPerDay,
];

/// In the largest unit that does not leave a rest, or roughly.
String describeLasting(int seconds, Strings strings) => switch (seconds) {
  0 => strings.lastingAlways,
  < Duration.secondsPerMinute => strings.lastingSeconds(seconds),
  < Duration.secondsPerHour => strings.lastingMinutes(
    seconds ~/ Duration.secondsPerMinute,
  ),
  < Duration.secondsPerDay => strings.lastingHours(
    seconds ~/ Duration.secondsPerHour,
  ),
  _ when seconds % (7 * Duration.secondsPerDay) == 0 => strings.lastingWeeks(
    seconds ~/ (7 * Duration.secondsPerDay),
  ),
  _ => strings.lastingDays(seconds ~/ Duration.secondsPerDay),
};

/// How long the next messages of a chat last, for everyone in it.
class LastingTile extends StatelessWidget {
  const LastingTile(this.chat, {this.allowed = true, super.key});

  final ChatSummary chat;

  /// Whether this person can change it.
  final bool allowed;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return ListTile(
      contentPadding: EdgeInsets.zero,
      leading: const Icon(Icons.timer_outlined),
      title: Text(strings.lastingTitle),
      subtitle: Text(
        describeLasting(chat.lasting, strings),
        style: TextStyle(color: Palette.of(context).muted),
      ),
      onTap: allowed ? () => unawaited(_choose(context)) : null,
    );
  }

  Future<void> _choose(BuildContext context) async {
    final model = ModelScope.read(context);
    final strings = Strings.of(context);
    final seconds = await showDialog<int>(
      context: context,
      builder: (context) => SimpleDialog(
        title: Text(strings.lastingTitle),
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(24, 0, 24, 8),
            child: Text(
              strings.lastingBody,
              style: TextStyle(color: Palette.of(context).muted),
            ),
          ),
          for (final seconds in _choices)
            SimpleDialogOption(
              onPressed: () => Navigator.pop(context, seconds),
              child: Text(
                describeLasting(seconds, strings),
                style: seconds == chat.lasting
                    ? TextStyle(color: Theme.of(context).colorScheme.primary)
                    : null,
              ),
            ),
        ],
      ),
    );
    if (seconds == null || !context.mounted) return;
    final done = await attempt(
      context,
      () => model.tacita.setLasting(chat: chat.id, seconds: seconds),
    );
    if (done) await model.reload();
  }
}
