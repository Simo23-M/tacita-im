import 'dart:async';

import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../avatar.dart';
import '../badge.dart';
import '../browser/remote.dart';
import '../describe.dart';
import '../layout.dart';
import '../model.dart';
import '../mute.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'browser.dart';
import 'details.dart';
import 'devices.dart';
import 'group.dart';
import 'new_chat.dart';
import 'notifications.dart';
import 'profile.dart';
import 'public_id.dart';
import 'relays.dart';
import 'report.dart';
import 'requests.dart';
import 'search.dart';

/// The first screen. Behind the others there is the list of chats, or nothing if the
/// list is already beside them.
class ChatsScreen extends StatelessWidget {
  const ChatsScreen({super.key});

  @override
  Widget build(BuildContext context) => SplitScope.of(context)
      ? Scaffold(
          body: Center(
            child: Text(
              Strings.of(context).chooseChat,
              style: TextStyle(color: Palette.of(context).muted),
            ),
          ),
        )
      : const ChatList();
}

/// Every chat, the most recent first.
class ChatList extends StatelessWidget {
  const ChatList({this.navigator, this.selected, super.key});

  /// Where to open screens, if not in the navigator that holds this list.
  final GlobalKey<NavigatorState>? navigator;

  /// The chat that is open beside this list.
  final String? selected;

  @override
  Widget build(BuildContext context) {
    final model = ModelScope.of(context);
    final strings = Strings.of(context);
    final chats = model.chats;
    // This is itself in a browser.
    final page = switch (model.tacita) {
      final RemoteTacita page => page,
      _ => null,
    };
    NavigatorState navigate() =>
        navigator?.currentState ?? Navigator.of(context);
    return Scaffold(
      appBar: AppBar(
        titleSpacing: 24,
        title: Text(strings.appName),
        actions: [
          if (model.browser.active)
            IconButton(
              tooltip: strings.browserOn,
              icon: Icon(
                Icons.computer,
                color: Theme.of(context).colorScheme.primary,
              ),
              onPressed: () => navigate().open(const BrowserScreen()),
            ),
          // Only if there is something to know: the rest of the time it is in the profile.
          if (model.background case final status?
              when (model.system?.canNotify ?? false) &&
                  !(status.on && status.allowed && status.battery))
            IconButton(
              tooltip: strings.notifications,
              icon: Icon(
                status.on && status.allowed
                    ? Icons.notification_important_outlined
                    : Icons.notifications_off_outlined,
              ),
              onPressed: () => navigate().open(const NotificationsScreen()),
            ),
          if (chats != null && chats.isNotEmpty)
            IconButton(
              tooltip: strings.newChat,
              icon: const Icon(Icons.add),
              onPressed: () => navigate().open(const NewChatScreen()),
            ),
          IconButton(
            tooltip: strings.profile,
            icon: const Icon(Icons.account_circle_outlined),
            onPressed: () => navigate().open(const ProfileScreen()),
          ),
          // Not a `PopupMenuButton`, which needs a navigator above it: with enough space
          // this list is beside the navigator.
          MenuAnchor(
            menuChildren: [
              for (final (label, screen) in [
                (strings.shareContact, const PublicIdScreen()),
                (strings.relays, const RelaysScreen()),
                if (page == null) (strings.browser, const BrowserScreen()),
                (strings.report, ReportScreen(system: model.system)),
              ])
                MenuItemButton(
                  onPressed: () => navigate().open(screen),
                  child: Text(label),
                ),
              if (page != null)
                MenuItemButton(
                  onPressed: page.bye,
                  child: Text(strings.browserStop),
                ),
            ],
            builder: (_, menu, _) => IconButton(
              tooltip: strings.menu,
              icon: const Icon(Icons.more_vert),
              onPressed: () => menu.isOpen ? menu.close() : menu.open(),
            ),
          ),
          const SizedBox(width: 8),
        ],
      ),
      body: SafeArea(
        child: Column(
          children: [
            const ConnectionBanner(),
            if (chats != null)
              SearchBarButton(
                onTap: () => navigate().open(const SearchScreen()),
              ),
            if (model.requests.isNotEmpty)
              _RequestsRow(
                model.requests,
                onTap: () => navigate().open(const RequestsScreen()),
              ),
            Expanded(
              child: switch (chats) {
                null => const SizedBox.shrink(),
                [] => const _Empty(),
                _ => ListView(
                  children: [
                    for (final chat in chats)
                      _ChatRow(
                        chat,
                        selected: chat.id == selected,
                        onTap: () => navigate().openChat(chat.id),
                        onMenu: (at) =>
                            unawaited(_showMenu(navigate(), chat, at)),
                      ),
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

/// What can be done with a chat without opening it. In the navigator, because this list can
/// be beside it.
Future<void> _showMenu(
  NavigatorState navigator,
  ChatSummary chat,
  Offset at,
) async {
  final context = navigator.context;
  final strings = Strings.of(context);
  final overlay = navigator.overlay!.context.findRenderObject()! as RenderBox;
  final place = overlay.globalToLocal(at) & Size.zero;
  final action = await showMenu<_ChatAction>(
    context: context,
    position: RelativeRect.fromRect(place, Offset.zero & overlay.size),
    items: [
      PopupMenuItem(value: _ChatAction.details, child: Text(strings.details)),
      if (chat.state != ChatState.closed)
        PopupMenuItem(value: _ChatAction.mute, child: Text(strings.muteTitle)),
      PopupMenuItem(
        value: _ChatAction.delete,
        child: Text(deleteLabel(chat, strings)),
      ),
    ],
  );
  if (action == null || !context.mounted) return;
  switch (action) {
    case _ChatAction.details:
      navigator.open(
        chat.group ? GroupScreen(id: chat.id) : DetailsScreen(id: chat.id),
      );
    case _ChatAction.mute:
      await muteChat(context, chat);
    case _ChatAction.delete:
      // Its own screens may be the ones beside the list.
      await deleteChat(context, chat);
  }
}

enum _ChatAction { details, mute, delete }

class _Empty extends StatelessWidget {
  const _Empty();

  @override
  Widget build(BuildContext context) {
    final model = ModelScope.of(context);
    final strings = Strings.of(context);
    return LayoutBuilder(
      builder: (context, constraints) => CustomScrollView(
        slivers: [
          SliverFillRemaining(
            hasScrollBody: false,
            child: Padding(
              padding: pageMargins(constraints),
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
                  // A user has already said that they are new.
                  if (model.user == UserState.unneeded &&
                      model.tacita is! RemoteTacita)
                    for (final (label, screen) in [
                      (strings.useAccount, const UseAccountScreen()),
                      (strings.userTitle, const GlobalRelayScreen()),
                    ])
                      TextButton(
                        onPressed: () => unawaited(
                          Navigator.of(context).push(
                            MaterialPageRoute<void>(builder: (_) => screen),
                          ),
                        ),
                        child: Text(label),
                      ),
                  const Spacer(),
                  _Warning(strings),
                ],
              ),
            ),
          ),
        ],
      ),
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

/// Above the chats while strangers wait for an answer.
class _RequestsRow extends StatelessWidget {
  const _RequestsRow(this.requests, {required this.onTap});

  final List<ContactRequest> requests;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final unseen = requests.where((request) => !request.seen).length;
    return ListTile(
      contentPadding: const EdgeInsets.symmetric(horizontal: 24, vertical: 2),
      leading: const Icon(Icons.person_add_alt),
      title: Text(
        strings.requests,
        style: const TextStyle(fontSize: 17, fontWeight: FontWeight.w600),
      ),
      subtitle: unseen == 0 ? null : Text(strings.newRequests(unseen)),
      trailing: Text(
        '${requests.length}',
        style: TextStyle(
          color: unseen == 0
              ? Palette.of(context).muted
              : Theme.of(context).colorScheme.primary,
          fontSize: 15,
          fontWeight: FontWeight.w700,
        ),
      ),
      onTap: onTap,
    );
  }
}

class _ChatRow extends StatelessWidget {
  const _ChatRow(
    this.chat, {
    required this.selected,
    required this.onTap,
    required this.onMenu,
  });

  final ChatSummary chat;
  final bool selected;
  final VoidCallback onTap;

  /// Asks for a menu at this place of the screen.
  final void Function(Offset) onMenu;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = Palette.of(context).muted;
    final last = chat.last;
    final unread = chat.unread > 0;
    final title = chatName(chat, strings);
    final preview = switch (chat.state) {
      // What waits to be sent says more than why it waits.
      ChatState.invited || ChatState.asked when last != null => describePreview(
        last,
        title,
        strings,
      ),
      ChatState.invited => strings.stateInvited,
      ChatState.asked => strings.stateAsked,
      ChatState.connecting when chat.group => strings.stateWaitingGroup,
      ChatState.connecting => strings.stateConnecting,
      ChatState.closed when chat.group => strings.stateRemoved,
      ChatState.closed when chat.blocked => strings.stateBlocked,
      ChatState.closed => strings.stateClosed,
      ChatState.ready when last == null =>
        chat.answered ? strings.stateReady : strings.stateUnanswered,
      ChatState.ready => describePreview(last!, title, strings),
    };
    final tile = ListTile(
      leading: Avatar.of(chat, ModelScope.read(context).tacita),
      selected: selected,
      selectedTileColor: Palette.of(context).received,
      selectedColor: Theme.of(context).colorScheme.onSurface,
      contentPadding: const EdgeInsets.symmetric(horizontal: 24, vertical: 6),
      title: Row(
        children: [
          Flexible(
            child: ChatTitleText(
              chat,
              chatName(chat, strings),
              style: const TextStyle(fontSize: 17, fontWeight: FontWeight.w600),
            ),
          ),
          ChatBadge(chat),
          if (chat.muted != null)
            Padding(
              padding: const EdgeInsetsDirectional.only(start: 6),
              child: Icon(
                Icons.notifications_off_outlined,
                size: 15,
                color: muted,
                semanticLabel: strings.muted,
              ),
            ),
        ],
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
      onTap: onTap,
    );
    return GestureDetector(
      onLongPressStart: (press) => onMenu(press.globalPosition),
      onSecondaryTapUp: (tap) => onMenu(tap.globalPosition),
      child: tile,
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
  final title = chat?.title ?? '';
  if (title.isNotEmpty) return title;
  return chat?.state == ChatState.invited ? strings.invite : strings.unnamed;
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
      AppModel(user: UserState.moved) => (strings.userMoved, error),
      AppModel(connection: ConnectionStatus.wrongRelay) => (
        strings.problemWrongRelay,
        error,
      ),
      AppModel(:final RemoteTacita tacita, connection: ConnectionStatus.offline)
          when !tacita.linked =>
        (strings.pageAway, error),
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
