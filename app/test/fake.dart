import 'dart:async';
import 'dart:typed_data';

import 'package:tacita/src/rust/api.dart';

const goodRelay = 'key@relay.example';
const goodInvite = 'invite';

/// Stands in for the Rust side: same answers, no network and no disk.
class FakeTacita implements Tacita {
  final _updates = StreamController<AppUpdate>();
  final chatList = <ChatSummary>[];
  final messageLists = <String, List<ChatMessage>>{};
  final sent = <String>[];
  final unread = <String, int>{};
  final theirNames = <String, String>{};
  final yourNames = <String, String>{};
  final verified = <String>{};
  final companies = <String, Company>{};
  final blocked = <String>{};

  /// The chats where this device, a company's, has to wait.
  final waiting = <String>{};

  /// The domain of this device.
  String? ownDomain;
  bool? idle;

  /// What the core knows of each group.
  final groups = <String, GroupInfo>{};

  /// The changes asked for, in words.
  final changes = <String>[];
  bool readOnly = false;
  Problem? failure;
  int refreshes = 0;

  void update(AppUpdate update) => _updates.add(update);

  void add(
    String name,
    ChatState state, [
    List<ChatMessage> messages = const [],
  ]) {
    messageLists[name] = [...messages];
    chatList.add(_chat(name, state));
  }

  void addGroup(
    String name,
    GroupInfo info, {
    List<ChatMessage> messages = const [],
    ChatState state = ChatState.ready,
  }) {
    messageLists[name] = [...messages];
    groups[name] = info;
    chatList.add(_chat(name, state, group: true));
  }

  ChatSummary _chat(String name, ChatState state, {bool group = false}) =>
      ChatSummary(
        id: name,
        group: group,
        name: name,
        theirName: '',
        yourName: '',
        verified: false,
        blocked: false,
        mustWait: false,
        state: state,
        last: messageLists[name]?.firstOrNull,
        unread: unread[name] ?? 0,
      );

  /// The same chat without a name of this person's choice.
  ChatSummary unnamed(ChatSummary chat) => _summary(chat, name: '');

  T _answer<T>(T value) => failure == null ? value : throw failure!;

  @override
  Stream<AppUpdate> updates() {
    update(AppUpdate.chats);
    return _updates.stream;
  }

  @override
  Future<List<ChatSummary>> chats() async => _answer([
    for (final chat in chatList)
      ChatSummary(
        id: chat.id,
        group: chat.group,
        name: chat.name,
        theirName: theirNames[chat.id] ?? '',
        yourName: yourNames[chat.id] ?? '',
        verified: verified.contains(chat.id),
        company: companies[chat.id],
        blocked: blocked.contains(chat.id),
        mustWait: waiting.contains(chat.id),
        state: blocked.contains(chat.id) ? ChatState.closed : chat.state,
        last: messageLists[chat.id]?.firstOrNull,
        unread: unread[chat.id] ?? 0,
      ),
  ]);

  @override
  Future<void> markRead({required String chat}) async {
    if (readOnly) throw Problem.storage;
    unread.remove(chat);
  }

  @override
  Future<void> setIdle({required bool idle}) async => this.idle = idle;

  @override
  Future<List<ChatMessage>> messages({
    required String chat,
    required int limit,
  }) async => _answer(messageLists[chat]!.take(limit).toList());

  @override
  Future<void> send({required String chat, required String text}) async {
    _answer(null);
    sent.add(text);
    messageLists[chat]!.insert(0, text.from(outgoing: true, waiting: true));
  }

  @override
  Future<String?> lastRelay() async => goodRelay;

  @override
  Future<String?> lastName() async => yourNames.values.lastOrNull;

  /// The id of a new chat is `new`.
  @override
  Future<String> invite({
    required String name,
    required String yourName,
    required String relay,
  }) async {
    if (relay != goodRelay) throw Problem.invalidRelay;
    final id = _create(yourName, ChatState.invited);
    await rename(chat: id, name: name);
    return id;
  }

  String _create(String yourName, ChatState state) {
    _answer(null);
    add('new', state);
    chatList.last = _summary(chatList.last, name: '');
    yourNames['new'] = yourName;
    return 'new';
  }

  ChatSummary _summary(ChatSummary chat, {required String name}) => ChatSummary(
    id: chat.id,
    group: chat.group,
    name: name,
    theirName: '',
    yourName: '',
    verified: false,
    blocked: false,
    mustWait: false,
    state: chat.state,
    unread: 0,
  );

  @override
  Future<String?> inviteText({required String chat}) async => goodInvite;

  @override
  Future<QrCode?> inviteQr({required String chat}) async =>
      QrCode(size: 2, border: 4, squares: Uint8List.fromList([1, 0, 0, 1]));

  /// Pretends that the picture itself is the text.
  @override
  Future<String?> scan({
    required List<int> luma,
    required int width,
    required int height,
    required int stride,
  }) async => luma.isEmpty ? null : String.fromCharCodes(luma);

  @override
  Future<String> inviteHost({required String invite}) async =>
      invite == goodInvite ? 'relay.example' : throw Problem.invalidInvite;

  @override
  Future<String> accept({
    required String yourName,
    required String invite,
  }) async => _create(yourName, ChatState.ready);

  @override
  Future<void> introduce({
    required String chat,
    required String yourName,
  }) async => yourNames[chat] = yourName;

  @override
  Future<void> rename({required String chat, required String name}) async {
    final index = chatList.indexWhere((candidate) => candidate.id == chat);
    chatList[index] = _summary(chatList[index], name: name);
  }

  @override
  Future<void> deleteChat({required String chat}) async {
    _answer(null);
    chatList.removeWhere((candidate) => candidate.id == chat);
  }

  @override
  Future<SafetyCodes?> codes({required String chat}) async =>
      const SafetyCodes(yours: '11 22', theirs: '33 44');

  @override
  Future<void> setVerified({
    required String chat,
    required bool verified,
  }) async {
    _answer(null);
    verified ? this.verified.add(chat) : this.verified.remove(chat);
  }

  @override
  Future<QrCode?> comparisonQr({required String chat}) => inviteQr(chat: chat);

  /// The right code is `same`, and `other` is that of someone else.
  @override
  Future<bool?> compare({required String chat, required String scanned}) async {
    if (scanned == 'same') verified.add(chat);
    return switch (scanned) {
      'same' => true,
      'other' => false,
      _ => null,
    };
  }

  @override
  Future<void> block({required String chat}) async {
    _answer(null);
    blocked.add(chat);
  }

  @override
  Future<String?> company() async => ownDomain;

  @override
  Future<DnsRecord> companyRecord({required String domain}) async =>
      domain.contains('.')
      ? DnsRecord(name: '_tacita.$domain', value: 'tacita=0707')
      : throw Problem.invalidDomain;

  @override
  Future<void> becomeCompany({required String domain}) async {
    _answer(null);
    ownDomain = domain;
  }

  @override
  Future<void> leaveCompany() async => ownDomain = null;

  @override
  Future<String> createGroup({
    required String name,
    required String yourName,
    required List<String> chats,
  }) async {
    _answer(null);
    changes.add('create $name as $yourName with ${chats.join(' ')}');
    addGroup(name, groupOf());
    return name;
  }

  @override
  Future<GroupInfo> group({required String group}) async =>
      _answer(groups[group]!);

  @override
  Future<String> joinGroup({
    required String group,
    required String yourName,
  }) async {
    _answer(null);
    changes.add('join $group as $yourName');
    addGroup(group, groupOf(members: []), state: ChatState.connecting);
    return group;
  }

  Future<void> _change(String change) async {
    _answer(null);
    changes.add(change);
  }

  @override
  Future<void> inviteToGroup({required String group, required String chat}) =>
      _change('invite $chat');

  @override
  Future<void> cancelGroupInvite({
    required String group,
    required String chat,
  }) => _change('cancel $chat');

  @override
  Future<void> renameGroup({required String group, required String name}) =>
      _change('rename $name');

  @override
  Future<void> openGroup({required String group, required bool open}) =>
      _change('open $open');

  @override
  Future<void> setGroupAdmin({
    required String group,
    required String member,
    required bool admin,
  }) => _change('admin $member $admin');

  @override
  Future<void> removeFromGroup({
    required String group,
    required String member,
  }) => _change('remove $member');

  @override
  Future<void> refresh() async => refreshes++;

  @override
  void dispose() {}

  @override
  bool get isDisposed => false;
}

extension Texts on String {
  ChatMessage from({
    required bool outgoing,
    bool waiting = false,
    int time = 1767000000,
    String? author,
  }) => ChatMessage(
    text: this,
    author: author,
    outgoing: outgoing,
    waiting: waiting,
    time: time,
  );
}

GroupInfo groupOf({
  List<GroupMember>? members,
  List<GroupGuest> invited = const [],
  List<GroupGuest> contacts = const [],
  bool open = false,
  bool admin = false,
  bool changing = false,
}) => GroupInfo(
  members: members ?? [member('Me', you: true, admin: admin)],
  invited: invited,
  contacts: contacts,
  open: open,
  youAdmin: admin,
  youCanAdd: admin || open,
  changing: changing,
);

GroupMember member(
  String name, {
  bool you = false,
  bool admin = false,
  bool known = true,
  bool verified = false,
  String? theirName,
}) => GroupMember(
  id: name,
  name: name,
  theirName: theirName,
  known: known,
  verified: verified,
  you: you,
  admin: admin,
);

/// Something that happened in a group. Without an author it was this device's owner.
ChatMessage event(
  GroupEventKind kind, {
  String? author,
  String? person,
  bool aboutYou = false,
  String name = '',
}) => ChatMessage(
  text: '',
  author: author,
  event: GroupEvent(kind: kind, person: person, aboutYou: aboutYou, name: name),
  outgoing: author == null,
  waiting: false,
  time: 1767000000,
);

ChatMessage groupInvite(String name, {bool open = true, bool sent = false}) =>
    ChatMessage(
      text: '',
      invite: GroupInvite(group: name, name: name, open: open),
      outgoing: sent,
      waiting: false,
      time: 1767000000,
    );
