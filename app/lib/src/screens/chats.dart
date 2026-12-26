import 'dart:async';

import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../model.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'chat.dart';
import 'new_chat.dart';
import 'notifications.dart';

/// The first screen: every chat, the most recent first.
class ChatsScreen extends StatelessWidget {
  const ChatsScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final model = ModelScope.of(context);
    final strings = Strings.of(context);
    final chats = model.chats;
    return Scaffold(
      appBar: AppBar(
        titleSpacing: 24,
        title: Text(strings.appName),
        actions: [
          if (model.system != null)
            IconButton(
              tooltip: strings.notifications,
              icon: Icon(
                model.background?.on ?? true
                    ? Icons.notifications_none
                    : Icons.notifications_off_outlined,
              ),
              onPressed: () => _open(context, const NotificationsScreen()),
            ),
          if (chats != null && chats.isNotEmpty)
            IconButton(
              tooltip: strings.newChat,
              icon: const Icon(Icons.add),
              onPressed: () => _open(context, const NewChatScreen()),
            ),
          const SizedBox(width: 8),
        ],
      ),
      body: SafeArea(
        child: Column(
          children: [
            const ConnectionBanner(),
            Expanded(
              child: switch (chats) {
                null => const SizedBox.shrink(),
                [] => const _Empty(),
                _ => ListView(
                  children: [
                    for (final chat in chats) _ChatRow(chat),
                    Padding(
                      padding: const EdgeInsets.all(24),
                      child: _Warning(strings),
                    ),
                  ],
                ),
              },
            ),
          ],
        ),
      ),
    );
  }
}

void _open(BuildContext context, Widget screen) => unawaited(
  Navigator.of(context).push(MaterialPageRoute<void>(builder: (_) => screen)),
);

class _Empty extends StatelessWidget {
  const _Empty();

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return CustomScrollView(
      slivers: [
        SliverFillRemaining(
          hasScrollBody: false,
          child: Padding(
            padding: const EdgeInsets.all(24),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const Spacer(),
                Text(
                  strings.emptyTitle,
                  style: Theme.of(context).textTheme.headlineSmall,
                ),
                const SizedBox(height: 8),
                Text(
                  strings.emptyBody,
                  style: TextStyle(color: Palette.of(context).muted),
                ),
                const SizedBox(height: 32),
                const NewChatOptions(),
                const Spacer(),
                _Warning(strings),
              ],
            ),
          ),
        ),
      ],
    );
  }
}

/// Stays until an external audit is done (see the roadmap).
class _Warning extends StatelessWidget {
  const _Warning(this.strings);

  final Strings strings;

  @override
  Widget build(BuildContext context) => Text(
    strings.experimental,
    style: Theme.of(context).textTheme.bodySmall!
        .copyWith(color: Palette.of(context).muted),
  );
}

class _ChatRow extends StatelessWidget {
  const _ChatRow(this.chat);

  final ChatSummary chat;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = Palette.of(context).muted;
    final last = chat.last;
    final unread = chat.unread > 0;
    final preview = switch (chat.state) {
      ChatState.invited => strings.stateInvited,
      ChatState.connecting => strings.stateConnecting,
      ChatState.closed => strings.stateClosed,
      ChatState.ready when last == null => strings.stateReady,
      ChatState.ready when last!.outgoing => strings.previewYou(last.text),
      ChatState.ready => last!.text,
    };
    return ListTile(
      contentPadding: const EdgeInsets.symmetric(horizontal: 24, vertical: 6),
      title: Text(
        chatName(chat, strings),
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: const TextStyle(fontSize: 17, fontWeight: FontWeight.w600),
      ),
      subtitle: Text(
        preview.replaceAll('\n', ' '),
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: TextStyle(
          color: unread ? Theme.of(context).colorScheme.onSurface : muted,
          fontSize: 15,
        ),
      ),
      trailing: last == null
          ? null
          : Column(
              mainAxisAlignment: MainAxisAlignment.center,
              crossAxisAlignment: CrossAxisAlignment.end,
              children: [
                Text(
                  _when(last.time, Localizations.localeOf(context).toString()),
                  style: TextStyle(color: muted, fontSize: 13),
                ),
                if (unread) _Unread(chat.unread),
              ],
            ),
      onTap: () => _open(context, ChatScreen(id: chat.id)),
    );
  }
}

class _Unread extends StatelessWidget {
  const _Unread(this.count);

  final int count;

  @override
  Widget build(BuildContext context) => Text(
    count > 99 ? '99+' : '$count',
    semanticsLabel: Strings.of(context).unread(count),
    style: TextStyle(
      color: Theme.of(context).colorScheme.primary,
      fontSize: 15,
      fontWeight: FontWeight.w700,
    ),
  );
}

String chatName(ChatSummary? chat, Strings strings) {
  final name = chat?.name ?? '';
  return name.isEmpty ? strings.unnamed : name;
}

/// The time if it was today, otherwise the date.
String _when(int seconds, String locale) {
  final time = DateTime.fromMillisecondsSinceEpoch(seconds * 1000);
  final today = DateUtils.isSameDay(time, DateTime.now());
  return (today ? DateFormat.Hm(locale) : DateFormat.MMMd(locale)).format(time);
}

/// Appears only when something prevents messages from travelling.
class ConnectionBanner extends StatelessWidget {
  const ConnectionBanner({super.key});

  @override
  Widget build(BuildContext context) {
    final model = ModelScope.of(context);
    final strings = Strings.of(context);
    final error = Theme.of(context).colorScheme.error;
    final (text, color) = switch (model) {
      AppModel(storageFailing: true) => (strings.bannerStorage, error),
      AppModel(connection: ConnectionStatus.wrongRelay) => (
        strings.problemWrongRelay,
        error,
      ),
      AppModel(connection: ConnectionStatus.offline) => (
        strings.bannerOffline,
        Palette.of(context).muted,
      ),
      _ => (null, null),
    };
    if (text == null) return const SizedBox.shrink();
    return Semantics(
      liveRegion: true,
      child: Container(
        width: double.infinity,
        color: Palette.of(context).received,
        padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 10),
        child: Text(text, style: TextStyle(color: color, fontSize: 14)),
      ),
    );
  }
}
