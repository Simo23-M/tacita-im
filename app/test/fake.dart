import 'dart:async';
import 'dart:typed_data';

import 'package:tacita/src/browser/host.dart';
import 'package:tacita/src/browser/remote.dart';
import 'package:tacita/src/rust/api.dart';

const goodRelay = 'key@relay.example';
const goodInvite = 'invite';
const goodId = 'id';
const goodDevice = 'device';

/// Runs these same tests on what a browser shows: `--dart-define=BROWSER=true`.
const inBrowser = bool.fromEnvironment('BROWSER');

/// Stands in for the Rust side: same answers, no network and no disk.
class FakeTacita implements Tacita {
  /// What the app opens.
  Tacita get opened => inBrowser ? throughBrowser() : this;

  /// Seen from a page, which cannot tell the difference.
  RemoteTacita throughBrowser() {
    late final BrowserHost host;
    void later(void Function() receive) => scheduleMicrotask(receive);
    final remote = _Page(
      this,
      (message) => later(() => host.receive(message)),
      onBye: () {},
    );
    host = BrowserHost(
      this,
      send: (message) => later(() => remote.receive(message)),
      onChanged: () => host.tell(AppUpdate.chats),
      onBye: () {},
    );
    host.greet(AppUpdate.online);
    updates().listen(host.tell);
    return remote;
  }

  /// The code of the page that was linked, and what it has been told.
  String? page;
  StreamController<BrowserEvent>? _pageEvents;
  final toldPage = <Uint8List>[];
  static const goodPage = 'TACITA-WEB:PAGE';

  void pageSays(BrowserNews news, {Uint8List? message, Problem? problem}) =>
      _pageEvents!.add(
        BrowserEvent(
          news: news,
          message: message ?? Uint8List(0),
          problem: problem,
        ),
      );

  @override
  Future<String> readBrowserCode({required String text}) async =>
      switch (text) {
        goodPage => 'relay.example',
        'TACITA-WEB:OTHER' => throw Problem.unknownRelay,
        _ => throw Problem.invalidInvite,
      };

  @override
  Stream<BrowserEvent> linkBrowser({required String code}) {
    page = code;
    return (_pageEvents = StreamController()).stream;
  }

  @override
  void tellBrowser({required List<int> message}) =>
      toldPage.add(Uint8List.fromList(message));

  @override
  void closeBrowser() => page = null;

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
        answered: true,
        lasting: 0,
        place: Place.listed,
        mentioned: false,
        restored: false,
      );

  void setState(String chat, ChatState state) {
    final index = chatList.indexWhere((candidate) => candidate.id == chat);
    final old = chatList[index];
    chatList[index] = ChatSummary(
      id: old.id,
      group: old.group,
      name: old.name,
      theirName: '',
      yourName: '',
      verified: false,
      blocked: false,
      mustWait: false,
      state: state,
      unread: 0,
      answered: true,
      lasting: 0,
      place: Place.listed,
      mentioned: false,
      restored: false,
    );
  }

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
        picture: faces.contains(chat.id) ? 'tag' : null,
        state: blocked.contains(chat.id) ? ChatState.closed : chat.state,
        last: messageLists[chat.id]?.firstOrNull,
        unread: unread[chat.id] ?? 0,
        answered: !unanswered.contains(chat.id),
        mutedUntil: muted[chat.id],
        lasting: lasting[chat.id] ?? 0,
        place: places[chat.id] ?? Place.listed,
        wallpaper: wallpapers[chat.id],
        mentioned: mentioned.contains(chat.id),
        revised: revised[chat.id],
        restored: restoredChats.contains(chat.id),
      ),
  ]);

  /// The chats where nothing has come from the other side.
  final unanswered = <String>{};

  /// Until when each chat is quiet.
  final muted = <String, int>{};

  @override
  Future<void> mute({required String chat, int? until}) async {
    _answer(null);
    until == null ? muted.remove(chat) : muted[chat] = until;
  }

  /// Those that are not among the others, those where this person is mentioned, and those from
  /// a copy.
  final places = <String, Place>{};
  final mentioned = <String>{};
  final revised = <String, Revised>{};
  final restoredChats = <String>{};

  @override
  Future<void> setPlace({required String chat, required Place place}) async {
    _answer(null);
    places[chat] = place;
  }

  /// What is behind the messages of each chat.
  final wallpapers = <String, Wallpaper>{};

  @override
  Future<void> setWallpaper({required String chat, String? design}) async {
    _answer(null);
    design == null
        ? wallpapers.remove(chat)
        : wallpapers[chat] = Wallpaper(design: design);
  }

  @override
  Future<void> setWallpaperPhoto({
    required String chat,
    required List<int> photo,
  }) async {
    _answer(null);
    wallpapers[chat] = Wallpaper(photo: 'photo of ${photo.length}');
  }

  @override
  Future<Picture?> wallpaperPhoto({
    required String chat,
    required int side,
  }) async => wallpapers[chat]?.photo == null ? null : _picture;

  /// The questions asked, with their answers and whether many can be chosen.
  final polls = <(String, List<String>, bool)>[];

  @override
  Future<void> sendPoll({
    required String chat,
    required String question,
    required List<String> options,
    required bool multiple,
    int? answers,
  }) async {
    _answer(null);
    polls.add((question, options, multiple));
    answered.add(answers);
  }

  @override
  Future<void> vote({
    required String chat,
    required int message,
    required List<int> choices,
  }) async {
    _answer(null);
    acts.add('vote $message ${choices.join(' ')}'.trim());
  }

  @override
  Future<void> edit({
    required String chat,
    required int message,
    required String text,
  }) async {
    _answer(null);
    acts.add('edit $message $text');
  }

  @override
  Future<void> forward({
    required int message,
    required List<String> chats,
  }) async {
    _answer(null);
    acts.add('forward $message to ${chats.join(', ')}');
  }

  @override
  Future<List<FoundMessage>> findMessages({
    required String text,
    String? chat,
  }) async => _answer([
    for (final MapEntry(:key, :value) in messageLists.entries)
      if (chat == null || chat == key)
        for (final message in value)
          if (message.text.contains(text))
            FoundMessage(chat: key, message: message),
  ]);

  /// Whether the last copy has the files, and what opens the one that is there.
  bool? copiedFiles;
  static const copyKey = 'ABCD EFGH';

  @override
  Future<String> backUp({required String path, required bool withFiles}) async {
    _answer(null);
    copiedFiles = withFiles;
    return copyKey;
  }

  @override
  Future<Restored> restore({required String path, required String key}) async {
    _answer(null);
    if (key != copyKey) throw Problem.wrongBackupKey;
    add('Old', ChatState.closed, ['once'.from(outgoing: false, number: 1)]);
    restoredChats.add('Old');
    return const Restored(chats: 1, present: 2);
  }

  /// How long the messages of each chat last.
  final lasting = <String, int>{};

  @override
  Future<void> setLasting({required String chat, required int seconds}) async {
    _answer(null);
    lasting[chat] = seconds;
  }

  /// The code that opens the app, and how many times it was wrong.
  String? code;
  AppLock? codeLock;
  int wrongCodes = 0;

  @override
  Future<AppLock?> appLock() async => _answer(code == null ? null : codeLock);

  @override
  Future<void> setAppCode({required String code, required AppLock lock}) async {
    _answer(null);
    if (code.length < 4) throw Problem.invalidCode;
    this.code = code;
    codeLock = lock;
  }

  @override
  Future<void> setAppLock({required AppLock lock}) async {
    _answer(null);
    codeLock = lock;
  }

  @override
  Future<void> removeAppLock() async {
    _answer(null);
    code = null;
  }

  @override
  Future<CodeAnswer> tryAppCode({required String code}) async {
    _answer(null);
    if (code == this.code) return const CodeAnswer(right: true);
    final wait = ++wrongCodes > 4;
    return CodeAnswer(right: false, waitUntil: wait ? 1767000000 : null);
  }

  /// What was asked for messages, in words.
  final acts = <String>[];

  @override
  Future<void> deleteMessage({
    required String chat,
    required int message,
    required bool everywhere,
  }) async {
    _answer(null);
    acts.add('delete $message${everywhere ? ' everywhere' : ''}');
    messageLists[chat]!.removeWhere((it) => it.number == message);
  }

  @override
  Future<void> react({
    required String chat,
    required int message,
    required String emoji,
  }) async {
    _answer(null);
    acts.add('react $message $emoji'.trim());
  }

  @override
  Future<Draft> prepareDocument({
    required String name,
    required List<int> data,
  }) async {
    _answer(null);
    if (data.isEmpty) throw Problem.emptyFile;
    return Draft(
      kind: FileKind.document,
      format: FileFormat.unknown,
      width: 0,
      height: 0,
      duration: 0,
      reduced: false,
      name: name,
      preview: Uint8List(0),
      data: Uint8List.fromList(data),
    );
  }

  @override
  Future<void> markRead({required String chat}) async {
    if (readOnly) throw Problem.storage;
    unread.remove(chat);
    revised.remove(chat);
  }

  @override
  Future<void> setIdle({required bool idle}) async => this.idle = idle;

  @override
  Future<List<ChatMessage>> messages({
    required String chat,
    required int limit,
  }) async => _answer(messageLists[chat]!.take(limit).toList());

  @override
  Future<void> send({
    required String chat,
    required String text,
    required List<String> mentions,
    int? answers,
  }) async {
    _answer(null);
    await sending?.future;
    sent.add(text);
    called.add(mentions);
    answered.add(answers);
    messageLists[chat]!.insert(0, text.from(outgoing: true, waiting: true));
  }

  /// Whom each text calls.
  final called = <List<String>>[];

  /// Holds what is being sent, as a slow device would, until it completes.
  Completer<void>? sending;

  /// The call that the core would report.
  CallInfo? call;

  /// What was asked of the core about calls, in words.
  final callChanges = <String>[];

  /// Reports a new state of the call.
  void setCall(
    String chat,
    CallPhase phase, {
    bool outgoing = true,
    bool weak = false,
    int talked = 0,
    bool films = false,
    bool sees = false,
    List<CallPerson>? people,
    NoCamera? noCamera,
    Problem? problem,
  }) {
    call = CallInfo(
      people: people,
      chat: chat,
      outgoing: outgoing,
      phase: phase,
      weak: weak,
      talked: talked,
      films: films,
      sees: sees,
      noCamera: noCamera,
      problem: problem,
    );
    update(AppUpdate.call);
  }

  @override
  Future<void> startCall({required String chat, required bool video}) async {
    _answer(null);
    callChanges.add(video ? 'video call $chat' : 'call $chat');
    setCall(chat, CallPhase.reaching);
  }

  /// Who is speaking.
  List<String> voices = const [];

  @override
  List<String> speaking() => voices;

  /// For which groups the core was asked whether their calls are over.
  final checkedCalls = <String>[];

  @override
  Future<void> checkGroupCalls({required String chat}) async {
    _answer(null);
    checkedCalls.add(chat);
  }

  @override
  Future<CallInfo?> currentCall() async => _answer(call);

  @override
  Future<void> answerCall() async => callChanges.add('answer');

  @override
  Future<void> hangUp() async => callChanges.add('hang up');

  @override
  Future<void> muteCall({required bool muted}) async =>
      callChanges.add(muted ? 'mute' : 'unmute');

  @override
  Future<void> filmCall({required bool filming}) async =>
      callChanges.add(filming ? 'film' : 'stop filming');

  @override
  Future<void> lookAtCall({String? person, required int lane}) async =>
      callChanges.add(['look', ?person].join(' '));

  @override
  Future<void> lookAway({required int lane}) async =>
      callChanges.add('look away');

  /// What was sent, with its caption.
  final sentFiles = <(Draft, String)>[];

  /// The files asked for, by message.
  final fetched = <int>[];
  final stickerList = <Sticker>[];

  Picture get _picture => Picture(
    width: 2,
    height: 1,
    pixels: Uint8List.fromList([255, 0, 0, 255, 0, 0, 255, 255]),
  );

  /// Nothing cannot be read, what begins with `m` moves, and with `l` is a large photo.
  @override
  Future<Draft> prepare({
    required List<int> data,
    required PictureUse purpose,
  }) async {
    _answer(null);
    if (data.isEmpty) throw Problem.badPicture;
    final moves = data.first == 'm'.codeUnitAt(0);
    final large = data.first == 'l'.codeUnitAt(0);
    final whole = large && purpose == PictureUse.fullPhoto;
    return Draft(
      kind: purpose == PictureUse.sticker
          ? FileKind.sticker
          : moves
          ? FileKind.animation
          : FileKind.photo,
      format: moves ? FileFormat.gif : FileFormat.jpeg,
      width: whole ? 4000 : 200,
      height: whole ? 2000 : 100,
      duration: 0,
      name: '',
      reduced: large && !whole,
      preview: Uint8List(1),
      data: Uint8List.fromList(data),
    );
  }

  @override
  Future<Draft> preparePixels({
    required int width,
    required int height,
    required List<int> pixels,
    required PictureUse purpose,
  }) => prepare(data: pixels, purpose: purpose);

  /// Videos begin with a `v`.
  @override
  Future<bool> isVideo({required List<int> data}) async =>
      data.firstOrNull == 'v'.codeUnitAt(0);

  @override
  Future<Draft> prepareVideo({
    required List<int> data,
    required bool note,
    required Picture moment,
    required int duration,
  }) async {
    if (data.length == 1) throw Problem.badPicture;
    return Draft(
      kind: note ? FileKind.videoNote : FileKind.video,
      format: FileFormat.mp4,
      width: moment.width,
      height: moment.height,
      duration: duration,
      name: '',
      reduced: false,
      preview: Uint8List(1),
      data: Uint8List.fromList(data),
    );
  }

  @override
  Future<Draft> prepareVoice({
    required List<int> data,
    required List<int> levels,
    required int duration,
  }) async => Draft(
    kind: FileKind.voice,
    format: FileFormat.ogg,
    width: 0,
    height: 0,
    duration: duration,
    name: '',
    reduced: false,
    preview: Uint8List.fromList(levels),
    data: Uint8List.fromList(data),
  );

  @override
  Future<void> sendFile({
    required String chat,
    required Draft draft,
    required String caption,
    int? answers,
    int? once,
  }) async {
    _answer(null);
    sentFiles.add((draft, caption));
    answered.add(answers);
    sentOnce.add(once);
    final message = fileMessage(
      draft.kind,
      state: FileState.sending,
      caption: caption,
      outgoing: true,
      once: once,
    );
    messageLists[chat]!.insert(0, message);
  }

  @override
  Future<void> fetchFile({required int message}) async {
    _answer(null);
    fetched.add(message);
  }

  @override
  Future<Uint8List> file({required int message}) async =>
      _answer(Uint8List.fromList([message]));

  @override
  Future<Picture> picture({required int message, required int side}) async =>
      _picture;

  @override
  Future<Animation?> animation({
    required int message,
    required int side,
  }) async => null;

  @override
  Future<Picture> preview({required List<int> data, required int side}) async =>
      _picture;

  @override
  Future<Animation?> previewAnimation({
    required List<int> data,
    required int side,
  }) async => data.first == 'm'.codeUnitAt(0) ? FakeAnimation(_picture) : null;

  @override
  Future<List<Sticker>> stickers() async => _answer([...stickerList]);

  @override
  Future<Uint8List> sticker({required int id}) async =>
      Uint8List.fromList([id]);

  @override
  Future<void> addSticker({required Draft draft}) async {
    _answer(null);
    final id = stickerList.length + 1;
    stickerList.insert(0, Sticker(id: id, width: 512, height: 512));
  }

  @override
  Future<void> addReceivedSticker({required int message}) async => addSticker(
    draft: await prepare(data: [message], purpose: PictureUse.sticker),
  );

  @override
  Future<void> sendSticker({
    required String chat,
    required int id,
    int? answers,
  }) async => sendFile(
    chat: chat,
    draft: await prepare(data: [id], purpose: PictureUse.sticker),
    caption: '',
    answers: answers,
  );

  @override
  Future<void> forgetSticker({required int id}) async =>
      stickerList.removeWhere((sticker) => sticker.id == id);

  /// The message that each of those sent answers, and how it can be opened.
  final answered = <int?>[];
  final sentOnce = <int?>[];

  /// The photos opened, which cannot be again.
  final openedOnce = <int>[];

  @override
  Future<Picture> openOnce({required int message, required int side}) async {
    _answer(null);
    if (openedOnce.contains(message)) throw Problem.noFile;
    openedOnce.add(message);
    for (final list in messageLists.values) {
      final at = list.indexWhere((it) => it.file?.message == message);
      if (at >= 0) list[at] = spentPhoto(outgoing: false);
    }
    return _picture;
  }

  String profileName = '';
  Uint8List profilePicture = Uint8List(0);
  bool receipts = true;

  @override
  Future<Profile> profile() async => _answer(
    Profile(
      name: profileName.isEmpty
          ? yourNames.values.lastOrNull ?? ''
          : profileName,
      picture: profilePicture,
      receipts: receipts,
    ),
  );

  @override
  Future<void> setProfileName({required String name}) async {
    _answer(null);
    profileName = name;
  }

  @override
  Future<void> setProfilePicture({required List<int> picture}) async {
    _answer(null);
    profilePicture = Uint8List.fromList(picture);
  }

  @override
  Future<void> setReceipts({required bool wanted}) async {
    _answer(null);
    receipts = wanted;
  }

  /// The chats where the other person has a picture.
  final faces = <String>{};

  @override
  Future<Picture?> chatPicture({
    required String chat,
    required int side,
  }) async => faces.contains(chat) ? _picture : null;

  /// Where people register, if there is such a relay.
  String? globalAddress;

  /// The first is the one to propose.
  final relayList = [goodRelay];

  @override
  Future<List<KnownRelay>> relays() async => _answer([
    for (final address in relayList)
      KnownRelay(
        address: address,
        host: address.split('@').last,
        chats: address == goodRelay ? chatList.length : 0,
        global: address == globalAddress,
      ),
  ]);

  @override
  Future<void> addRelay({required String relay}) async {
    _answer(null);
    if (!relay.contains('@')) throw Problem.invalidRelay;
    relayList.add(relay);
  }

  @override
  Future<void> removeRelay({required String relay}) async =>
      relayList.remove(relay);

  @override
  Future<void> preferRelay({required String relay}) async => relayList
    ..remove(relay)
    ..insert(0, relay);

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
    answered: true,
    lasting: 0,
    place: chat.place,
    mentioned: chat.mentioned,
    restored: chat.restored,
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
  Future<CodeInfo> readCode({required String text}) async => switch (text) {
    goodInvite => const CodeInfo(host: 'relay.example', kind: CodeKind.invite),
    goodId => const CodeInfo(host: 'relay.example', kind: CodeKind.publicId),
    goodDevice => const CodeInfo(host: 'relay.example', kind: CodeKind.device),
    _ => throw Problem.invalidInvite,
  };

  /// The devices of this person, and those that wait for an answer.
  final deviceList = <OwnDevice>[];
  final candidates = <NewDevice>[];

  /// What was asked about devices, in words.
  final deviceChanges = <String>[];
  String? digits;
  bool unlinked = false;
  bool closed = false;

  @override
  void dispose() => closed = true;

  @override
  bool get isDisposed => closed;

  @override
  Future<List<OwnDevice>> devices() async => _answer([...deviceList]);

  @override
  Future<DeviceCode> deviceCode({required String relay}) async {
    _answer(null);
    if (relay != goodRelay) throw Problem.invalidRelay;
    deviceChanges.add('show');
    return DeviceCode(
      text: goodDevice,
      qr: await inviteQr(chat: ''),
    );
  }

  @override
  Future<void> hideDeviceCode() async => deviceChanges.add('hide');

  @override
  Future<List<NewDevice>> newDevices() async => _answer([...candidates]);

  @override
  Future<void> approveDevice({
    required int id,
    required String thisName,
  }) async {
    _answer(null);
    deviceChanges.add('approve $id from $thisName');
    final device = candidates.removeLast();
    candidates.add(
      NewDevice(
        id: id,
        name: device.name,
        digits: device.digits,
        approved: true,
      ),
    );
  }

  @override
  Future<void> refuseDevice({required int id}) async {
    _answer(null);
    deviceChanges.add('refuse $id');
    candidates.removeWhere((device) => device.id == id);
  }

  @override
  Future<void> unlinkDevice({required String id}) async {
    _answer(null);
    deviceChanges.add('unlink $id');
    deviceList.removeWhere((device) => device.id == id);
  }

  @override
  Future<String> linkTo({required String code, required String name}) async {
    _answer(null);
    if (code != goodDevice) throw Problem.invalidInvite;
    deviceChanges.add('ask as $name');
    return digits = '1234 5678';
  }

  @override
  Future<String?> linkDigits() async => _answer(digits);

  @override
  Future<void> cancelLink() async {
    deviceChanges.add('cancel');
    digits = null;
  }

  @override
  Future<bool> isUnlinked() async => unlinked;

  @override
  Future<String> request({
    required String code,
    required String name,
    required String yourName,
    required String text,
  }) async {
    final id = _create(yourName, ChatState.asked);
    await rename(chat: id, name: name);
    messageLists[id]!.add(text.from(outgoing: true));
    return id;
  }

  /// This device's public id.
  String? ownId;
  final requestList = <ContactRequest>[];

  /// The answers given to requests, in words.
  final answers = <String>[];

  void addRequest(int id, String name, String text) => requestList.insert(
    0,
    ContactRequest(
      id: id,
      name: name,
      text: text,
      time: 1767000000,
      seen: false,
    ),
  );

  @override
  Future<List<ContactRequest>> requests() async => _answer([...requestList]);

  @override
  Future<void> markRequestsSeen() async {
    if (readOnly) throw Problem.storage;
    for (final (index, request) in requestList.indexed) {
      requestList[index] = ContactRequest(
        id: request.id,
        name: request.name,
        text: request.text,
        time: request.time,
        seen: true,
      );
    }
  }

  @override
  Future<String> acceptRequest({
    required int id,
    required String yourName,
  }) async {
    final chat = _create(yourName, ChatState.ready);
    final request = requestList.singleWhere((request) => request.id == id);
    messageLists[chat]!.add(request.text.from(outgoing: false));
    answers.add('accept $id as $yourName');
    requestList.remove(request);
    return chat;
  }

  @override
  Future<void> refuseRequest({required int id, required bool block}) async {
    _answer(null);
    answers.add('${block ? 'block' : 'delete'} $id');
    requestList.removeWhere((request) => request.id == id);
  }

  @override
  Future<String?> publicId() async => ownId;

  /// Whether it came with the app.
  bool globalFixed = true;

  @override
  Future<GlobalRelay> globalRelay() async =>
      _answer(GlobalRelay(address: globalAddress, fixed: globalFixed));

  @override
  Future<void> setGlobalRelay({String? address}) async {
    _answer(null);
    if (address != null && !address.contains('@')) throw Problem.invalidRelay;
    globalAddress = address;
  }

  /// Whether they are on another device now.
  bool moved = false;

  /// The only one that works.
  String? recoveryKey;
  int _recoveryKeys = 0;

  @override
  Future<RecoveryState> recovery() async => _answer(switch (recoveryKey) {
    _ when await user() != UserState.registered => RecoveryState.unavailable,
    null => RecoveryState.missing,
    _ => RecoveryState.ready,
  });

  @override
  Future<String> createRecoveryKey() async {
    _answer(null);
    return recoveryKey = 'AAAA-BBBB-CCCC-DDDD-EEEE-FFFF-000${++_recoveryKeys}';
  }

  @override
  Future<void> recover({required String key}) async {
    _answer(null);
    if (key.length < 28) throw Problem.invalidRecovery;
    if (key != recoveryKey) throw Problem.unknownRecovery;
    ownNickname = const NicknameInfo(
      name: 'ann',
      host: 'global',
      here: true,
      lost: false,
    );
  }

  /// What [nickname] answers, and what each search finds.
  NicknameInfo ownNickname = const NicknameInfo(here: false, lost: false);
  final people = <String, List<FoundPerson>>{};
  final silentRelays = <SilentRelay>[];
  final searches = <String>[];

  @override
  Future<UserState> user() async => _answer(switch (ownNickname) {
    _ when globalAddress == null => UserState.unneeded,
    _ when moved => UserState.moved,
    NicknameInfo(name: _?, lost: false) => UserState.registered,
    _ => UserState.missing,
  });

  @override
  Future<NicknameInfo> nickname() async => _answer(ownNickname);

  @override
  Future<void> takeNickname({
    required String name,
    required String relay,
  }) async {
    _answer(null);
    if (name.length < 3) throw Problem.invalidNickname;
    if (people.containsKey(name)) throw Problem.nicknameTaken;
    if (globalAddress == null &&
        ownNickname.host == null &&
        relay != goodRelay) {
      throw Problem.invalidRelay;
    }
    ownNickname = NicknameInfo(
      name: name,
      host: globalAddress == null ? 'relay.example' : 'global',
      here: true,
      lost: false,
    );
    if (globalAddress != null) ownId ??= 'TACITA:FIRST';
  }

  @override
  Future<void> receiveNicknameHere() async {
    _answer(null);
    ownNickname = NicknameInfo(
      name: ownNickname.name,
      host: ownNickname.host,
      here: true,
      lost: false,
    );
  }

  @override
  Future<void> dropNickname() async {
    _answer(null);
    ownNickname = NicknameInfo(
      host: ownNickname.host,
      here: false,
      lost: false,
    );
  }

  @override
  Future<SearchResult> search({required String name}) async {
    _answer(null);
    if (name.length < 3) throw Problem.invalidNickname;
    searches.add(name);
    return SearchResult(
      name: name.toLowerCase(),
      found: people[name.toLowerCase()] ?? const [],
      silent: [...silentRelays],
    );
  }

  @override
  Future<QrCode?> publicIdQr() async =>
      ownId == null ? null : inviteQr(chat: '');

  @override
  Future<void> createPublicId({required String relay}) async {
    _answer(null);
    if (relay != goodRelay && (relay.isNotEmpty || ownId == null)) {
      throw Problem.invalidRelay;
    }
    ownId = ownId == null ? 'TACITA:FIRST' : 'TACITA:SECOND';
  }

  @override
  Future<void> deletePublicId() async => ownId = null;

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
      SafetyCodes(yours: '11 22', theirs: '33 44', devices: theirDevices);

  /// From how many the other people read.
  int theirDevices = 1;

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
}

/// The pictures of these tests are not real, and a page reads some by itself.
class _Page extends RemoteTacita {
  _Page(this._fake, super.say, {required super.onBye});

  final FakeTacita _fake;

  @override
  Future<Picture> preview({required List<int> data, required int side}) =>
      _fake.preview(data: data, side: side);

  @override
  Future<Animation?> previewAnimation({
    required List<int> data,
    required int side,
  }) => _fake.previewAnimation(data: data, side: side);

  @override
  Future<Picture> picture({required int message, required int side}) =>
      _fake.picture(message: message, side: side);

  @override
  Future<Picture> openOnce({required int message, required int side}) =>
      _fake.openOnce(message: message, side: side);

  @override
  Future<Picture?> chatPicture({required String chat, required int side}) =>
      _fake.chatPicture(chat: chat, side: side);

  @override
  Future<Picture?> wallpaperPhoto({required String chat, required int side}) =>
      _fake.wallpaperPhoto(chat: chat, side: side);

  @override
  Future<Animation?> animation({required int message, required int side}) =>
      _fake.animation(message: message, side: side);
}

int _last = 1000;

/// For messages that the others would not recognise.
int _next() => ++_last;

/// So far away that a test can always edit.
const _never = 253402300799;

extension Texts on String {
  ChatMessage from({
    required bool outgoing,
    bool waiting = false,
    int time = 1767000000,
    String? author,
    int? number,
    bool? arrived,
    Quote? quote,
    List<Reaction> reactions = const [],
    bool deleted = false,
    int lasting = 0,
    bool edited = false,
    int? editableUntil,
    bool forwarded = false,
    List<String> mentions = const [],
    bool mentionsYou = false,
    Poll? poll,
  }) => ChatMessage(
    poll: poll,
    edited: edited,
    editableUntil: editableUntil ?? (outgoing ? _never : null),
    forwarded: forwarded,
    mentions: mentions,
    mentionsYou: mentionsYou,
    number: number ?? _next(),
    known: number != null,
    deleted: deleted,
    lasting: lasting,
    reactions: reactions,
    arrived: arrived,
    quote: quote,
    spent: false,
    later: false,
    text: this,
    author: author,
    outgoing: outgoing,
    waiting: waiting,
    time: time,
  );
}

class FakeAnimation implements Animation {
  FakeAnimation(this._picture);

  final Picture _picture;

  @override
  Future<Frame> advance() async => Frame(picture: _picture, duration: 100);

  @override
  void dispose() {}

  @override
  bool get isDisposed => false;
}

ChatMessage fileMessage(
  FileKind kind, {
  FileState state = FileState.here,
  String caption = '',
  bool outgoing = false,
  int message = 7,
  int size = 3 * 1024 * 1024,
  int width = 200,
  int height = 100,
  int? once,
  String name = '',
}) => ChatMessage(
  number: message,
  known: true,
  deleted: false,
  edited: false,
  editableUntil: outgoing ? _never : null,
  forwarded: false,
  mentions: const [],
  mentionsYou: false,
  lasting: 0,
  reactions: const [],
  spent: false,
  later: false,
  text: caption,
  file: ChatFile(
    message: message,
    kind: kind,
    format: FileFormat.jpeg,
    state: state,
    progress: 0.5,
    width: width,
    height: height,
    duration: 0,
    size: size,
    preview: once == null ? Uint8List(1) : Uint8List(0),
    once: once,
    name: name,
  ),
  outgoing: outgoing,
  waiting: state == FileState.sending,
  time: 1767000000,
);

/// A photo to open once of which nothing is left.
ChatMessage spentPhoto({required bool outgoing}) => ChatMessage(
  number: 7,
  known: true,
  deleted: false,
  edited: false,
  forwarded: false,
  mentions: const [],
  mentionsYou: false,
  lasting: 0,
  reactions: const [],
  text: '',
  spent: true,
  later: false,
  outgoing: outgoing,
  waiting: false,
  time: 1767000000,
);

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
  mention: theirName ?? name,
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
  bool? sent,
  int lasting = 0,
}) => ChatMessage(
  number: _next(),
  known: false,
  deleted: false,
  edited: false,
  forwarded: false,
  mentions: const [],
  mentionsYou: false,
  lasting: 0,
  reactions: const [],
  spent: false,
  later: false,
  text: '',
  author: author,
  event: GroupEvent(
    kind: kind,
    person: person,
    aboutYou: aboutYou,
    name: name,
    lasting: lasting,
  ),
  outgoing: sent ?? author == null,
  waiting: false,
  time: 1767000000,
);

ChatMessage groupInvite(String name, {bool open = true, bool sent = false}) =>
    ChatMessage(
      number: _next(),
      known: false,
      deleted: false,
      edited: false,
      forwarded: false,
      mentions: const [],
      mentionsYou: false,
      lasting: 0,
      reactions: const [],
      spent: false,
      later: false,
      text: '',
      invite: GroupInvite(group: name, name: name, open: open),
      outgoing: sent,
      waiting: false,
      time: 1767000000,
    );

ChatMessage pastCall(
  CallOutcome outcome, {
  bool outgoing = true,
  int talked = 0,
}) => ChatMessage(
  number: _next(),
  known: false,
  deleted: false,
  edited: false,
  forwarded: false,
  mentions: const [],
  mentionsYou: false,
  lasting: 0,
  reactions: const [],
  spent: false,
  later: false,
  text: '',
  call: PastCall(outcome: outcome, talked: talked),
  outgoing: outgoing,
  waiting: false,
  time: 1_700_000_000,
);

ChatMessage pastGroupCall({
  bool over = true,
  bool outgoing = false,
  int talked = 0,
}) => ChatMessage(
  number: _next(),
  known: false,
  deleted: false,
  edited: false,
  forwarded: false,
  mentions: const [],
  mentionsYou: false,
  lasting: 0,
  reactions: const [],
  spent: false,
  later: false,
  text: '',
  groupCall: PastGroupCall(over: over, talked: talked),
  outgoing: outgoing,
  waiting: false,
  time: 1_700_000_000,
);
