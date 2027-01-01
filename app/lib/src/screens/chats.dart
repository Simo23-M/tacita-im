import 'dart:async';

import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../avatar.dart';
import '../badge.dart';
import '../browser/remote.dart';
import '../describe.dart';
import '../file_view.dart';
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

/// Every chat, the most recent first. Those that were put away are behind a row.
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
    final all = model.chats;
    final chats = all?.where((it) => it.place != Place.archived).toList();
    final archived = [...?all?.where((it) => it.place == Place.archived)];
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
        title: Text(
          strings.appName,
          style: const TextStyle(
            fontSize: 28,
            fontWeight: FontWeight.w800,
            letterSpacing: -0.8,
          ),
        ),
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
      floatingActionButton: all == null || all.isEmpty
          ? null
          : FloatingActionButton(
              // This list can be beside the navigator, where nothing flies.
              heroTag: null,
              tooltip: strings.newChat,
              onPressed: () => navigate().open(const NewChatScreen()),
              child: const Icon(Icons.add),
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
                [] when archived.isEmpty => const _Empty(),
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
                    if (archived.isNotEmpty)
                      _ArchivedRow(
                        archived,
                        onTap: () => navigate().open(const ArchivedScreen()),
                      ),
                    Padding(
                      // The button must not cover it.
                      padding: const EdgeInsets.fromLTRB(24, 24, 24, 96),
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

/// The chats that were put away.
class ArchivedScreen extends StatelessWidget {
  const ArchivedScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final navigator = Navigator.of(context);
    return Scaffold(
      appBar: AppBar(title: Text(strings.archived)),
      body: SafeArea(
        child: ListView(
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(24, 8, 24, 8),
              child: Text(
                strings.archivedBody,
                style: TextStyle(color: Palette.of(context).muted),
              ),
            ),
            for (final chat
                in ModelScope.of(context).chats ?? const <ChatSummary>[])
              if (chat.place == Place.archived)
                _ChatRow(
                  chat,
                  selected: false,
                  onTap: () => navigator.openChat(chat.id),
                  onMenu: (at) => unawaited(_showMenu(navigator, chat, at)),
                ),
          ],
        ),
      ),
    );
  }
}

class _ArchivedRow extends StatelessWidget {
  const _ArchivedRow(this.chats, {required this.onTap});

  final List<ChatSummary> chats;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => ListTile(
    contentPadding: const EdgeInsets.symmetric(horizontal: 24, vertical: 2),
    leading: const Icon(Icons.archive_outlined),
    title: Text(Strings.of(context).archived),
    trailing: Text(
      '${chats.length}',
      style: TextStyle(color: Palette.of(context).muted, fontSize: 15),
    ),
    onTap: onTap,
  );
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
      PopupMenuItem(value: const _Details(), child: Text(strings.details)),
      for (final (place, label) in [
        if (chat.place == Place.pinned)
          (Place.listed, strings.unpin)
        else
          (Place.pinned, strings.pin),
        if (chat.place == Place.archived)
          (Place.listed, strings.unarchive)
        else
          (Place.archived, strings.archive),
      ])
        PopupMenuItem(value: _Put(place), child: Text(label)),
      if (chat.state != ChatState.closed)
        PopupMenuItem(value: const _Mute(), child: Text(strings.muteTitle)),
      PopupMenuItem(
        value: const _Delete(),
        child: Text(deleteLabel(chat, strings)),
      ),
    ],
  );
  if (action == null || !context.mounted) return;
  switch (action) {
    case _Details():
      navigator.open(
        chat.group ? GroupScreen(id: chat.id) : DetailsScreen(id: chat.id),
      );
    case _Mute():
      await muteChat(context, chat);
    case _Put(:final place):
      final model = ModelScope.read(context);
      final done = await attempt(
        context,
        () => model.tacita.setPlace(chat: chat.id, place: place),
      );
      if (done) await model.reload();
    case _Delete():
      // Its own screens may be the ones beside the list.
      await deleteChat(context, chat);
  }
}

sealed class _ChatAction {
  const _ChatAction();
}

class _Details extends _ChatAction {
  const _Details();
}

class _Mute extends _ChatAction {
  const _Mute();
}

class _Delete extends _ChatAction {
  const _Delete();
}

class _Put extends _ChatAction {
  const _Put(this.place);

  final Place place;
}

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
      ChatState.closed when chat.restored => strings.stateRestored,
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
      selectedTileColor: Palette.of(context).sent,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(18)),
      selectedColor: Theme.of(context).colorScheme.onSurface,
      contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 5),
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
          for (final (icon, label) in [
            if (chat.place == Place.pinned)
              (Icons.push_pin_outlined, strings.pinned),
            if (chat.muted != null)
              (Icons.notifications_off_outlined, strings.muted),
          ])
            Padding(
              padding: const EdgeInsetsDirectional.only(start: 6),
              child: Icon(icon, size: 15, color: muted, semanticLabel: label),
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
                  style: TextStyle(
                    color: unread
                        ? Theme.of(context).colorScheme.primary
                        : muted,
                    fontSize: 13,
                    fontWeight: unread ? FontWeight.w600 : null,
                  ),
                ),
                const SizedBox(height: 4),
                if (unread)
                  _Unread(chat.unread, called: chat.mentioned)
                else if (chat.revised case final revised?)
                  Icon(
                    Icons.edit_outlined,
                    size: 17,
                    color: Theme.of(context).colorScheme.primary,
                    semanticLabel: strings.messagesEdited(revised.count),
                  ),
              ],
            ),
      onTap: onTap,
    );
    return GestureDetector(
      onLongPressStart: (press) => onMenu(press.globalPosition),
      onSecondaryTapUp: (tap) => onMenu(tap.globalPosition),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 8),
        // For the colour of the one that is open.
        child: Material(type: MaterialType.transparency, child: tile),
      ),
    );
  }
}

class _Unread extends StatelessWidget {
  const _Unread(this.count, {required this.called});

  final int count;

  /// Someone has called this person by name.
  final bool called;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    return Container(
      constraints: const BoxConstraints(minWidth: 22),
      padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
      decoration: ShapeDecoration(
        color: colors.primary,
        shape: const StadiumBorder(),
      ),
      child: Text(
        '${called ? '@ ' : ''}${count > 99 ? '99+' : '$count'}',
        semanticsLabel: called
            ? Strings.of(context).unreadCalled(count)
            : Strings.of(context).unread(count),
        textAlign: TextAlign.center,
        style: TextStyle(
          color: colors.onPrimary,
          fontSize: 13,
          fontWeight: FontWeight.w700,
        ),
      ),
    );
  }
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
