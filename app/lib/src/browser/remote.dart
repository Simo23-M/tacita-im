import 'dart:async';
import 'dart:math';
import 'dart:typed_data';
import 'dart:ui' as ui;

import '../rust/api.dart';
import 'wire.dart';

/// The chats of a device seen from a page: each method asks the device, which has them all.
/// The screens do not know the difference.
class RemoteTacita implements Tacita {
  RemoteTacita(this._say, {required this.onBye});

  /// Called only between a greeting and [lost].
  final void Function(Uint8List message) _say;

  /// It is over: the device has said so, or this page.
  final void Function() onBye;

  final _updates = StreamController<AppUpdate>();

  /// The questions without an answer, the oldest first.
  final _questions = <int, _Question>{};
  int _asked = 0;
  bool _linked = false;

  /// Throws [OtherVersion] if the two cannot understand each other.
  void receive(Uint8List message) {
    final fields = unpack(message);
    switch (fields.next<String>()) {
      case Say.hello:
        if (fields.integer() != wireVersion) throw const OtherVersion();
        _linked = true;
        // Neither knows what the other has received.
        _questions.forEach(_send);
        _updates
          ..add(fields.choice(AppUpdate.values))
          ..add(AppUpdate.chats);
      case Say.update:
        _updates.add(fields.choice(AppUpdate.values));
      case Say.answer:
        _questions.remove(fields.integer())?.done.complete(fields.next());
      case Say.problem:
        final question = _questions.remove(fields.integer());
        final name = fields.next<String?>();
        question?.done.completeError(
          name == null
              ? StateError('the device could not')
              : Problem.values.byName(name),
        );
      case Say.bye:
        _linked = false;
        onBye();
    }
  }

  /// Whether the device can be asked now.
  bool get linked => _linked;

  /// The connection is lost. The questions wait for the next greeting.
  void lost() {
    if (!_linked) return;
    _linked = false;
    _updates.add(AppUpdate.offline);
  }

  /// Answered as soon as the device is there.
  Future<void> here() => _ask('here');

  /// Ends it from this side.
  void bye() {
    if (_linked) _say(pack([Say.bye]));
    _linked = false;
    onBye();
  }

  Future<T> _ask<T>(String method, [List<Object?> arguments = const []]) async {
    final question = _Question(method, arguments);
    final number = _asked++;
    _questions[number] = question;
    if (_linked) _send(number, question);
    return await question.done.future as T;
  }

  Future<List<T>> _askList<T>(
    String method, [
    List<Object?> arguments = const [],
  ]) async => [
    for (final item in await _ask<List<Object?>>(method, arguments)) item as T,
  ];

  void _send(int number, _Question question) => _say(
    pack([
      Say.ask,
      number,
      _questions.keys.first,
      question.method,
      question.arguments,
    ]),
  );

  @override
  Stream<AppUpdate> updates() => _updates.stream;

  @override
  Future<List<ChatSummary>> chats() => _askList('chats');

  @override
  Future<List<ChatMessage>> messages({
    required String chat,
    required int limit,
  }) => _askList('messages', [chat, limit]);

  @override
  Future<List<ContactRequest>> requests() => _askList('requests');

  @override
  Future<GroupInfo> group({required String group}) => _ask('group', [group]);

  @override
  Future<SafetyCodes?> codes({required String chat}) => _ask('codes', [chat]);

  @override
  Future<QrCode?> comparisonQr({required String chat}) =>
      _ask('comparisonQr', [chat]);

  @override
  Future<QrCode?> inviteQr({required String chat}) => _ask('inviteQr', [chat]);

  @override
  Future<String?> inviteText({required String chat}) =>
      _ask('inviteText', [chat]);

  @override
  Future<String?> publicId() => _ask('publicId');

  @override
  Future<QrCode?> publicIdQr() => _ask('publicIdQr');

  @override
  Future<CodeInfo> readCode({required String text}) => _ask('readCode', [text]);

  @override
  Future<Profile> profile() => _ask('profile');

  @override
  Future<void> setProfileName({required String name}) =>
      _ask('setProfileName', [name]);

  @override
  Future<void> setProfilePicture({required List<int> picture}) =>
      _ask('setProfilePicture', [_bytes(picture)]);

  @override
  Future<void> setReceipts({required bool wanted}) =>
      _ask('setReceipts', [wanted]);

  @override
  Future<Picture?> chatPicture({
    required String chat,
    required int side,
  }) async {
    final file = await _ask<Uint8List?>('chatPicture', [chat, side]);
    return file == null ? null : preview(data: file, side: side);
  }

  @override
  Future<List<KnownRelay>> relays() => _askList('relays');

  @override
  Future<void> addRelay({required String relay}) => _ask('addRelay', [relay]);

  @override
  Future<void> removeRelay({required String relay}) =>
      _ask('removeRelay', [relay]);

  @override
  Future<void> preferRelay({required String relay}) =>
      _ask('preferRelay', [relay]);

  @override
  Future<String?> company() => _ask('company');

  @override
  Future<DnsRecord> companyRecord({required String domain}) =>
      _ask('companyRecord', [domain]);

  @override
  Future<Uint8List> file({required int message}) => _ask('file', [message]);

  @override
  Future<Picture> picture({required int message, required int side}) async =>
      _read(await _ask('picture', [message, side]), side);

  @override
  Future<Picture> openOnce({required int message, required int side}) async =>
      _read(await _ask('openOnce', [message, side]), side);

  @override
  Future<Animation?> animation({
    required int message,
    required int side,
  }) async {
    final file = await _ask<Uint8List?>('animation', [message]);
    return file == null ? null : previewAnimation(data: file, side: side);
  }

  /// Read here, where the browser keeps its decoders away from everything else.
  @override
  Future<Picture> preview({required List<int> data, required int side}) =>
      _read(data, side);

  @override
  Future<Animation?> previewAnimation({
    required List<int> data,
    required int side,
  }) async {
    final codec = await _open(data, side);
    if (codec.frameCount > 1) return _LocalAnimation(codec);
    codec.dispose();
    return null;
  }

  @override
  Future<List<Sticker>> stickers() => _askList('stickers');

  @override
  Future<Uint8List> sticker({required int id}) => _ask('sticker', [id]);

  @override
  Future<Draft> prepare({
    required List<int> data,
    required PictureUse purpose,
  }) => _ask('prepare', [_bytes(data), purpose]);

  @override
  Future<Draft> preparePixels({
    required int width,
    required int height,
    required List<int> pixels,
    required PictureUse purpose,
  }) => _ask('preparePixels', [width, height, _bytes(pixels), purpose]);

  /// They must first be made smaller, which a page cannot do yet.
  @override
  Future<bool> isVideo({required List<int> data}) async => false;

  @override
  Future<Draft> prepareVideo({
    required List<int> data,
    required bool note,
    required Picture moment,
    required int duration,
  }) async => throw Problem.badPicture;

  /// The page has no microphone yet.
  @override
  Future<Draft> prepareVoice({
    required List<int> data,
    required List<int> levels,
    required int duration,
  }) async => throw Problem.badPicture;

  @override
  Future<void> refresh() => _ask('refresh');

  @override
  Future<void> checkGroupCalls({required String chat}) =>
      _ask('checkGroupCalls', [chat]);

  @override
  Future<void> send({
    required String chat,
    required String text,
    required List<String> mentions,
    int? answers,
  }) => _ask('send', [chat, text, answers, mentions]);

  @override
  Future<void> sendPoll({
    required String chat,
    required String question,
    required List<String> options,
    required bool multiple,
    int? answers,
  }) => _ask('sendPoll', [chat, question, options, multiple, answers]);

  @override
  Future<void> vote({
    required String chat,
    required int message,
    required List<int> choices,
  }) => _ask('vote', [chat, message, choices]);

  @override
  Future<void> edit({
    required String chat,
    required int message,
    required String text,
  }) => _ask('edit', [chat, message, text]);

  @override
  Future<void> forward({required int message, required List<String> chats}) =>
      _ask('forward', [message, chats]);

  @override
  Future<List<FoundMessage>> findMessages({
    required String text,
    String? chat,
  }) => _askList('findMessages', [text, chat]);

  @override
  Future<void> setPlace({required String chat, required Place place}) =>
      _ask('setPlace', [chat, place]);

  @override
  Future<void> setWallpaper({required String chat, String? design}) =>
      _ask('setWallpaper', [chat, design]);

  @override
  Future<void> setWallpaperPhoto({
    required String chat,
    required List<int> photo,
  }) => _ask('setWallpaperPhoto', [chat, _bytes(photo)]);

  @override
  Future<Picture?> wallpaperPhoto({
    required String chat,
    required int side,
  }) async {
    final file = await _ask<Uint8List?>('wallpaperPhoto', [chat, side]);
    return file == null ? null : preview(data: file, side: side);
  }

  // The file would be on the device. A page does not offer it.
  @override
  Future<String> backUp({
    required String path,
    required bool withFiles,
  }) async => throw Problem.storage;

  @override
  Future<Restored> restore({required String path, required String key}) async =>
      throw Problem.storage;

  @override
  Future<Draft> prepareDocument({
    required String name,
    required List<int> data,
  }) => _ask('prepareDocument', [name, _bytes(data)]);

  @override
  Future<void> deleteMessage({
    required String chat,
    required int message,
    required bool everywhere,
  }) => _ask('deleteMessage', [chat, message, everywhere]);

  @override
  Future<void> react({
    required String chat,
    required int message,
    required String emoji,
  }) => _ask('react', [chat, message, emoji]);

  @override
  Future<void> mute({required String chat, int? until}) =>
      _ask('mute', [chat, until]);

  @override
  Future<void> setLasting({required String chat, required int seconds}) =>
      _ask('setLasting', [chat, seconds]);

  @override
  Future<void> sendFile({
    required String chat,
    required Draft draft,
    required String caption,
    int? answers,
    int? once,
  }) => _ask('sendFile', [chat, draft, caption, answers, once]);

  @override
  Future<void> sendSticker({
    required String chat,
    required int id,
    int? answers,
  }) => _ask('sendSticker', [chat, id, answers]);

  @override
  Future<void> fetchFile({required int message}) =>
      _ask('fetchFile', [message]);

  @override
  Future<void> addSticker({required Draft draft}) =>
      _ask('addSticker', [draft]);

  @override
  Future<void> addReceivedSticker({required int message}) =>
      _ask('addReceivedSticker', [message]);

  @override
  Future<void> forgetSticker({required int id}) => _ask('forgetSticker', [id]);

  @override
  Future<void> markRead({required String chat}) => _ask('markRead', [chat]);

  @override
  Future<void> markRequestsSeen() => _ask('markRequestsSeen');

  @override
  Future<String> invite({
    required String name,
    required String yourName,
    required String relay,
  }) => _ask('invite', [name, yourName, relay]);

  @override
  Future<String> accept({required String yourName, required String invite}) =>
      _ask('accept', [yourName, invite]);

  @override
  Future<String> request({
    required String code,
    required String name,
    required String yourName,
    required String text,
  }) => _ask('request', [code, name, yourName, text]);

  @override
  Future<String> acceptRequest({required int id, required String yourName}) =>
      _ask('acceptRequest', [id, yourName]);

  @override
  Future<void> refuseRequest({required int id, required bool block}) =>
      _ask('refuseRequest', [id, block]);

  @override
  Future<void> introduce({required String chat, required String yourName}) =>
      _ask('introduce', [chat, yourName]);

  @override
  Future<void> rename({required String chat, required String name}) =>
      _ask('rename', [chat, name]);

  @override
  Future<void> setVerified({required String chat, required bool verified}) =>
      _ask('setVerified', [chat, verified]);

  @override
  Future<bool?> compare({required String chat, required String scanned}) =>
      _ask('compare', [chat, scanned]);

  @override
  Future<void> block({required String chat}) => _ask('block', [chat]);

  @override
  Future<void> deleteChat({required String chat}) => _ask('deleteChat', [chat]);

  @override
  Future<void> createPublicId({required String relay}) =>
      _ask('createPublicId', [relay]);

  @override
  Future<void> deletePublicId() => _ask('deletePublicId');

  @override
  Future<UserState> user() async => UserState.values.byName(await _ask('user'));

  // These belong to the device.

  @override
  Future<RecoveryState> recovery() async => RecoveryState.unavailable;

  @override
  Future<String> createRecoveryKey() async => throw Problem.notFirstDevice;

  @override
  Future<void> recover({required String key}) async =>
      throw Problem.deviceInUse;

  @override
  Future<GlobalRelay> globalRelay() async => const GlobalRelay(fixed: true);

  @override
  Future<void> setGlobalRelay({String? address}) async =>
      throw Problem.notFirstDevice;

  @override
  Future<NicknameInfo> nickname() => _ask('nickname');

  @override
  Future<SearchResult> search({required String name}) => _ask('search', [name]);

  @override
  Future<void> takeNickname({required String name, required String relay}) =>
      _ask('takeNickname', [name, relay]);

  @override
  Future<void> receiveNicknameHere() => _ask('receiveNicknameHere');

  @override
  Future<void> dropNickname() => _ask('dropNickname');

  @override
  Future<void> becomeCompany({required String domain}) =>
      _ask('becomeCompany', [domain]);

  @override
  Future<void> leaveCompany() => _ask('leaveCompany');

  @override
  Future<String> createGroup({
    required String name,
    required String yourName,
    required List<String> chats,
  }) => _ask('createGroup', [name, yourName, chats]);

  @override
  Future<String> joinGroup({required String group, required String yourName}) =>
      _ask('joinGroup', [group, yourName]);

  @override
  Future<void> inviteToGroup({required String group, required String chat}) =>
      _ask('inviteToGroup', [group, chat]);

  @override
  Future<void> cancelGroupInvite({
    required String group,
    required String chat,
  }) => _ask('cancelGroupInvite', [group, chat]);

  @override
  Future<void> renameGroup({required String group, required String name}) =>
      _ask('renameGroup', [group, name]);

  @override
  Future<void> openGroup({required String group, required bool open}) =>
      _ask('openGroup', [group, open]);

  @override
  Future<void> setGroupAdmin({
    required String group,
    required String member,
    required bool admin,
  }) => _ask('setGroupAdmin', [group, member, admin]);

  @override
  Future<void> removeFromGroup({
    required String group,
    required String member,
  }) => _ask('removeFromGroup', [group, member]);

  // The device goes on by itself, whatever the page does.
  @override
  Future<void> setIdle({required bool idle}) async {}

  // Calls stay on the device.
  @override
  Future<CallInfo?> currentCall() async => null;

  @override
  List<String> speaking() => const [];

  // The devices of a person are linked from one another, and a page is not one of them.

  @override
  Future<List<OwnDevice>> devices() async => const [];

  @override
  Future<bool> isUnlinked() async => false;

  @override
  Future<String?> linkDigits() async => null;

  @override
  Future<List<NewDevice>> newDevices() async => const [];

  @override
  Future<DeviceCode> deviceCode({required String relay}) async =>
      throw Problem.notFirstDevice;

  @override
  Future<void> hideDeviceCode() async {}

  @override
  Future<void> approveDevice({
    required int id,
    required String thisName,
  }) async => throw Problem.notFirstDevice;

  @override
  Future<void> refuseDevice({required int id}) async =>
      throw Problem.notFirstDevice;

  @override
  Future<void> unlinkDevice({required String id}) async =>
      throw Problem.notFirstDevice;

  @override
  Future<String> linkTo({required String code, required String name}) async =>
      throw Problem.deviceInUse;

  @override
  Future<void> cancelLink() async {}

  @override
  Future<void> startCall({required String chat, required bool video}) async =>
      throw Problem.noCalls;

  @override
  Future<void> answerCall() async {}

  @override
  Future<void> hangUp() async {}

  // The code is of the device. A page is closed by closing it.
  @override
  Future<AppLock?> appLock() async => null;

  @override
  Future<void> setAppCode({
    required String code,
    required AppLock lock,
  }) async {}

  @override
  Future<void> setAppLock({required AppLock lock}) async {}

  @override
  Future<void> removeAppLock() async {}

  @override
  Future<CodeAnswer> tryAppCode({required String code}) async =>
      const CodeAnswer(right: true);

  @override
  Future<void> muteCall({required bool muted}) async {}

  @override
  Future<void> filmCall({required bool filming}) async {}

  @override
  Future<void> lookAtCall({String? person, required int lane}) async {}

  @override
  Future<void> lookAway({required int lane}) async {}

  // So do the camera and the other pages.
  @override
  Future<String?> scan({
    required List<int> luma,
    required int width,
    required int height,
    required int stride,
  }) async => null;

  @override
  Future<String> readBrowserCode({required String text}) async =>
      throw Problem.invalidInvite;

  @override
  Stream<BrowserEvent> linkBrowser({required String code}) =>
      Stream.error(Problem.invalidInvite);

  @override
  void tellBrowser({required List<int> message}) {}

  @override
  void closeBrowser() {}

  @override
  void dispose() => unawaited(_updates.close());

  @override
  bool get isDisposed => _updates.isClosed;
}

/// The app on the device and the page are of different versions.
class OtherVersion implements Exception {
  const OtherVersion();
}

class _Question {
  _Question(this.method, this.arguments);

  final String method;
  final List<Object?> arguments;
  final done = Completer<Object?>();
}

Uint8List _bytes(List<int> data) =>
    data is Uint8List ? data : Uint8List.fromList(data);

/// At most `side` pixels long.
Future<ui.Codec> _open(List<int> data, int side) async {
  try {
    return await ui.instantiateImageCodecWithSize(
      await ui.ImmutableBuffer.fromUint8List(_bytes(data)),
      getTargetSize: (width, height) => switch ((width, height)) {
        _ when width <= side && height <= side => const ui.TargetImageSize(),
        _ when width > height => ui.TargetImageSize(
          width: side,
          height: max(1, height * side ~/ width),
        ),
        _ => ui.TargetImageSize(
          width: max(1, width * side ~/ height),
          height: side,
        ),
      },
    );
  } catch (_) {
    throw Problem.badPicture;
  }
}

Future<Picture> _read(List<int> data, int side) async {
  final codec = await _open(data, side);
  try {
    return (await _next(codec)).picture;
  } finally {
    codec.dispose();
  }
}

Future<Frame> _next(ui.Codec codec) async {
  final ui.FrameInfo frame;
  try {
    frame = await codec.getNextFrame();
  } catch (_) {
    throw Problem.badPicture;
  }
  final image = frame.image;
  final pixels = await image.toByteData();
  final picture = Picture(
    width: image.width,
    height: image.height,
    pixels: Uint8List.sublistView(pixels ?? (throw Problem.badPicture)),
  );
  image.dispose();
  return Frame(picture: picture, duration: frame.duration.inMilliseconds);
}

class _LocalAnimation implements Animation {
  _LocalAnimation(this._codec);

  final ui.Codec _codec;
  bool _disposed = false;

  @override
  Future<Frame> advance() => _next(_codec);

  @override
  void dispose() {
    _disposed = true;
    _codec.dispose();
  }

  @override
  bool get isDisposed => _disposed;
}
