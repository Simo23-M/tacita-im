import 'dart:async';
import 'dart:math';
import 'dart:typed_data';

import '../journal.dart';
import '../rust/api.dart';
import 'wire.dart';

/// Answers a page with the chats of this device.
///
/// It can do what is listed in [_methods] and nothing else. Not calls, which need a
/// microphone here, and not linking other pages.
class BrowserHost {
  BrowserHost(
    this._tacita, {
    required this.send,
    required this.onChanged,
    required this.onBye,
  });

  final Tacita _tacita;
  final void Function(Uint8List message) send;

  /// The page has changed something: what is on this screen must be read again.
  final void Function() onChanged;

  /// The page has asked to end.
  final void Function() onBye;

  /// By the number of the question, until the page says that it has them.
  final _answers = <int, Future<Uint8List>>{};

  /// For another page, which knows nothing of what the last one asked.
  BrowserHost anew() =>
      BrowserHost(_tacita, send: send, onChanged: onChanged, onBye: onBye);

  void bye() => send(pack([Say.bye]));

  /// Begins, also again after the connection was lost.
  void greet(AppUpdate connection) =>
      send(pack([Say.hello, wireVersion, connection]));

  void tell(AppUpdate update) => send(pack([Say.update, update]));

  Future<void> receive(Uint8List message) async {
    try {
      final fields = unpack(message);
      switch (fields.next<String>()) {
        case Say.ask:
          final number = fields.integer();
          final oldest = fields.integer();
          _answers.removeWhere((number, _) => number < oldest);
          // Asked again if the answer was lost: doing it twice would send two messages.
          final answer = _answers[number] ??= _answer(
            number,
            fields.next(),
            fields.fields(),
          );
          send(await answer);
        case Say.bye:
          onBye();
      }
    } catch (error, stack) {
      // From a page that has something wrong. It will wait in vain, and nothing else.
      journal.note(error, stack);
    }
  }

  Future<Uint8List> _answer(int number, String method, Fields from) async {
    try {
      final (:changes, :run) = _methods[method] ?? (throw ArgumentError());
      final result = await run(_tacita, from);
      if (changes) onChanged();
      return pack([Say.answer, number, result]);
    } catch (error, stack) {
      journal.note(error, stack);
      return pack([Say.problem, number, error is Problem ? error : null]);
    }
  }
}

typedef _Run = Future<Object?> Function(Tacita tacita, Fields from);
typedef _Method = ({bool changes, _Run run});

_Method _reads(_Run run) => (changes: false, run: run);
_Method _changes(_Run run) => (changes: true, run: run);

final _methods = <String, _Method>{
  // Asked now and then, to know whether this device is still there.
  'here': _reads((_, _) async => null),
  'chats': _reads((tacita, _) => tacita.chats()),
  'messages': _reads(
    (tacita, from) => tacita.messages(chat: from.next(), limit: from.integer()),
  ),
  'requests': _reads((tacita, _) => tacita.requests()),
  'group': _reads((tacita, from) => tacita.group(group: from.next())),
  'codes': _reads((tacita, from) => tacita.codes(chat: from.next())),
  'comparisonQr': _reads(
    (tacita, from) => tacita.comparisonQr(chat: from.next()),
  ),
  'inviteQr': _reads((tacita, from) => tacita.inviteQr(chat: from.next())),
  'inviteText': _reads((tacita, from) => tacita.inviteText(chat: from.next())),
  'publicId': _reads((tacita, _) => tacita.publicId()),
  'publicIdQr': _reads((tacita, _) => tacita.publicIdQr()),
  'readCode': _reads((tacita, from) => tacita.readCode(text: from.next())),
  'profile': _reads((tacita, _) => tacita.profile()),
  'setProfileName': _changes(
    (tacita, from) => tacita.setProfileName(name: from.next()),
  ),
  'setProfilePicture': _changes(
    (tacita, from) => tacita.setProfilePicture(picture: from.next<Uint8List>()),
  ),
  'setReceipts': _changes(
    (tacita, from) => tacita.setReceipts(wanted: from.next()),
  ),
  'chatPicture': _reads(_chatPicture),
  'relays': _reads((tacita, _) => tacita.relays()),
  'addRelay': _changes((tacita, from) => tacita.addRelay(relay: from.next())),
  'removeRelay': _changes(
    (tacita, from) => tacita.removeRelay(relay: from.next()),
  ),
  'preferRelay': _changes(
    (tacita, from) => tacita.preferRelay(relay: from.next()),
  ),
  'company': _reads((tacita, _) => tacita.company()),
  'companyRecord': _reads(
    (tacita, from) => tacita.companyRecord(domain: from.next()),
  ),
  'file': _reads((tacita, from) => tacita.file(message: from.integer())),
  'picture': _reads(_picture),
  // Asked again it gives the same answer, until the page says that it has it.
  'openOnce': _changes(_openOnce),
  'animation': _reads(_animation),
  'stickers': _reads((tacita, _) => tacita.stickers()),
  'sticker': _reads((tacita, from) => tacita.sticker(id: from.integer())),
  'prepare': _reads(
    (tacita, from) => tacita.prepare(
      data: from.next<Uint8List>(),
      purpose: from.choice(PictureUse.values),
    ),
  ),
  'preparePixels': _reads(
    (tacita, from) => tacita.preparePixels(
      width: from.integer(),
      height: from.integer(),
      pixels: from.next<Uint8List>(),
      purpose: from.choice(PictureUse.values),
    ),
  ),
  'refresh': _reads((tacita, _) => tacita.refresh()),
  'checkGroupCalls': _reads(
    (tacita, from) => tacita.checkGroupCalls(chat: from.next()),
  ),
  'send': _changes(
    (tacita, from) => tacita.send(
      chat: from.next(),
      text: from.next(),
      answers: from.maybeInteger(),
      mentions: from.list(),
    ),
  ),
  'sendPoll': _changes(
    (tacita, from) => tacita.sendPoll(
      chat: from.next(),
      question: from.next(),
      options: from.list(),
      multiple: from.next(),
      answers: from.maybeInteger(),
    ),
  ),
  'vote': _changes(
    (tacita, from) => tacita.vote(
      chat: from.next(),
      message: from.integer(),
      choices: from.integers(),
    ),
  ),
  'edit': _changes(
    (tacita, from) => tacita.edit(
      chat: from.next(),
      message: from.integer(),
      text: from.next(),
    ),
  ),
  'forward': _changes(
    (tacita, from) =>
        tacita.forward(message: from.integer(), chats: from.list()),
  ),
  'findMessages': _reads(
    (tacita, from) => tacita.findMessages(text: from.next(), chat: from.next()),
  ),
  'setPlace': _changes(
    (tacita, from) =>
        tacita.setPlace(chat: from.next(), place: from.choice(Place.values)),
  ),
  'setWallpaper': _changes(
    (tacita, from) =>
        tacita.setWallpaper(chat: from.next(), design: from.next()),
  ),
  'setWallpaperPhoto': _changes(
    (tacita, from) => tacita.setWallpaperPhoto(
      chat: from.next(),
      photo: from.next<Uint8List>(),
    ),
  ),
  'wallpaperPhoto': _reads(_wallpaperPhoto),
  'prepareDocument': _reads(
    (tacita, from) =>
        tacita.prepareDocument(name: from.next(), data: from.next<Uint8List>()),
  ),
  'deleteMessage': _changes(
    (tacita, from) => tacita.deleteMessage(
      chat: from.next(),
      message: from.integer(),
      everywhere: from.next(),
    ),
  ),
  'react': _changes(
    (tacita, from) => tacita.react(
      chat: from.next(),
      message: from.integer(),
      emoji: from.next(),
    ),
  ),
  'mute': _changes(
    (tacita, from) =>
        tacita.mute(chat: from.next(), until: from.maybeInteger()),
  ),
  'setLasting': _changes(
    (tacita, from) =>
        tacita.setLasting(chat: from.next(), seconds: from.integer()),
  ),
  'sendFile': _changes(
    (tacita, from) => tacita.sendFile(
      chat: from.next(),
      draft: from.next(),
      caption: from.next(),
      answers: from.maybeInteger(),
      once: from.maybeInteger(),
    ),
  ),
  'sendSticker': _changes(
    (tacita, from) => tacita.sendSticker(
      chat: from.next(),
      id: from.integer(),
      answers: from.maybeInteger(),
    ),
  ),
  'fetchFile': _changes(
    (tacita, from) => tacita.fetchFile(message: from.integer()),
  ),
  'addSticker': _changes(
    (tacita, from) => tacita.addSticker(draft: from.next()),
  ),
  'addReceivedSticker': _changes(
    (tacita, from) => tacita.addReceivedSticker(message: from.integer()),
  ),
  'forgetSticker': _changes(
    (tacita, from) => tacita.forgetSticker(id: from.integer()),
  ),
  'markRead': _changes((tacita, from) => tacita.markRead(chat: from.next())),
  'markRequestsSeen': _changes((tacita, _) => tacita.markRequestsSeen()),
  'invite': _changes(
    (tacita, from) => tacita.invite(
      name: from.next(),
      yourName: from.next(),
      relay: from.next(),
    ),
  ),
  'accept': _changes(
    (tacita, from) => tacita.accept(yourName: from.next(), invite: from.next()),
  ),
  'request': _changes(
    (tacita, from) => tacita.request(
      code: from.next(),
      name: from.next(),
      yourName: from.next(),
      text: from.next(),
    ),
  ),
  'acceptRequest': _changes(
    (tacita, from) =>
        tacita.acceptRequest(id: from.integer(), yourName: from.next()),
  ),
  'refuseRequest': _changes(
    (tacita, from) =>
        tacita.refuseRequest(id: from.integer(), block: from.next()),
  ),
  'introduce': _changes(
    (tacita, from) =>
        tacita.introduce(chat: from.next(), yourName: from.next()),
  ),
  'rename': _changes(
    (tacita, from) => tacita.rename(chat: from.next(), name: from.next()),
  ),
  'setVerified': _changes(
    (tacita, from) =>
        tacita.setVerified(chat: from.next(), verified: from.next()),
  ),
  'compare': _changes(
    (tacita, from) => tacita.compare(chat: from.next(), scanned: from.next()),
  ),
  'block': _changes((tacita, from) => tacita.block(chat: from.next())),
  'deleteChat': _changes(
    (tacita, from) => tacita.deleteChat(chat: from.next()),
  ),
  'createPublicId': _changes(
    (tacita, from) => tacita.createPublicId(relay: from.next()),
  ),
  'deletePublicId': _changes((tacita, _) => tacita.deletePublicId()),
  'user': _reads((tacita, _) async => (await tacita.user()).name),
  'nickname': _reads((tacita, _) => tacita.nickname()),
  'search': _reads((tacita, from) => tacita.search(name: from.next())),
  'takeNickname': _changes(
    (tacita, from) =>
        tacita.takeNickname(name: from.next(), relay: from.next()),
  ),
  'receiveNicknameHere': _changes((tacita, _) => tacita.receiveNicknameHere()),
  'dropNickname': _changes((tacita, _) => tacita.dropNickname()),
  'becomeCompany': _changes(
    (tacita, from) => tacita.becomeCompany(domain: from.next()),
  ),
  'leaveCompany': _changes((tacita, _) => tacita.leaveCompany()),
  'createGroup': _changes(
    (tacita, from) => tacita.createGroup(
      name: from.next(),
      yourName: from.next(),
      chats: from.list(),
    ),
  ),
  'joinGroup': _changes(
    (tacita, from) =>
        tacita.joinGroup(group: from.next(), yourName: from.next()),
  ),
  'inviteToGroup': _changes(
    (tacita, from) =>
        tacita.inviteToGroup(group: from.next(), chat: from.next()),
  ),
  'cancelGroupInvite': _changes(
    (tacita, from) =>
        tacita.cancelGroupInvite(group: from.next(), chat: from.next()),
  ),
  'renameGroup': _changes(
    (tacita, from) => tacita.renameGroup(group: from.next(), name: from.next()),
  ),
  'openGroup': _changes(
    (tacita, from) => tacita.openGroup(group: from.next(), open: from.next()),
  ),
  'setGroupAdmin': _changes(
    (tacita, from) => tacita.setGroupAdmin(
      group: from.next(),
      member: from.next(),
      admin: from.next(),
    ),
  ),
  'removeFromGroup': _changes(
    (tacita, from) =>
        tacita.removeFromGroup(group: from.next(), member: from.next()),
  ),
};

/// As a file, which is much smaller than its pixels. It has already been read here, so what
/// the page gets is not what a stranger has sent.
Future<Uint8List> _picture(Tacita tacita, Fields from) async => _write(
  tacita,
  await tacita.picture(message: from.integer(), side: from.integer()),
);

Future<Uint8List> _openOnce(Tacita tacita, Fields from) async => _write(
  tacita,
  await tacita.openOnce(message: from.integer(), side: from.integer()),
);

Future<Uint8List?> _chatPicture(Tacita tacita, Fields from) async {
  final picture = await tacita.chatPicture(
    chat: from.next(),
    side: from.integer(),
  );
  return picture == null ? null : _write(tacita, picture);
}

Future<Uint8List?> _wallpaperPhoto(Tacita tacita, Fields from) async {
  final photo = await tacita.wallpaperPhoto(
    chat: from.next(),
    side: from.integer(),
  );
  return photo == null ? null : _write(tacita, photo);
}

Future<Uint8List> _write(Tacita tacita, Picture picture) async {
  final transparent = _unmultiply(picture.pixels);
  final draft = await tacita.preparePixels(
    width: picture.width,
    height: picture.height,
    pixels: picture.pixels,
    // The only ones that can be transparent.
    purpose: transparent ? PictureUse.sticker : PictureUse.photo,
  );
  return draft.data;
}

/// Colours are multiplied by how much they cover, for drawing. Returns whether any did not
/// cover everything.
bool _unmultiply(Uint8List pixels) {
  var transparent = false;
  for (var at = 0; at + 3 < pixels.length; at += 4) {
    final alpha = pixels[at + 3];
    if (alpha == 255) continue;
    transparent = true;
    for (var colour = at; colour < at + 3 && alpha > 0; colour++) {
      pixels[colour] = min(255, (pixels[colour] * 255 / alpha).round());
    }
  }
  return transparent;
}

/// The whole file, or null if it does not move.
Future<Uint8List?> _animation(Tacita tacita, Fields from) async {
  final message = from.integer();
  final animation = await tacita.animation(message: message, side: 1);
  if (animation == null) return null;
  animation.dispose();
  return tacita.file(message: message);
}
