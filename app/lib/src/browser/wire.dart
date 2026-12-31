import 'package:flutter/services.dart';

import '../rust/api.dart';

/// Grows whenever anything here, or in the methods of `BrowserHost`, changes: the page
/// comes from a relay, and the app from elsewhere, so one can be older than the other.
const wireVersion = 12;

/// What the device and the page say to each other. See ADR 0033.
///
/// The page asks for the methods of [Tacita] by name, and the device answers. A question can
/// be repeated with the same number if the connection was lost, and has one effect only.
abstract final class Say {
  /// From the device, each time they meet: [wireVersion] and the [AppUpdate] that tells
  /// whether it is connected.
  static const hello = 'hello';

  /// From the page: the number of the question, the oldest that it still waits for, the
  /// method and its arguments.
  static const ask = 'ask';

  /// From the device: the number of the question and the result.
  static const answer = 'answer';

  /// Instead of an answer: the number, and the name of the [Problem] or null.
  static const problem = 'problem';

  /// From the device: an [AppUpdate].
  static const update = 'update';

  /// From either: this is the end.
  static const bye = 'bye';
}

Uint8List pack(List<Object?> message) =>
    Uint8List.sublistView(const _Codec().encodeMessage(message)!);

/// Throws a [FormatException], or something like it, if this is not a message.
Fields unpack(Uint8List message) {
  final list = const _Codec().decodeMessage(
    // Some numbers are found by their place, which must begin from zero.
    ByteData.sublistView(Uint8List.fromList(message)),
  );
  return Fields._(list! as List<Object?>);
}

/// The parts of a message or of an object, to be read in order.
class Fields {
  Fields._(this._values);

  final List<Object?> _values;
  int _at = 0;

  T next<T>() => _values[_at++] as T;

  /// JavaScript has one kind of number only.
  int integer() => next<num>().toInt();
  List<int> integers() => [for (final item in list<num>()) item.toInt()];
  int? maybeInteger() => next<num?>()?.toInt();

  List<T> list<T>() => [for (final item in next<List<Object?>>()) item as T];

  T choice<T extends Enum>(List<T> values) => values.byName(next());

  T? maybeChoice<T extends Enum>(List<T> values) => switch (next<String?>()) {
    final name? => values.byName(name),
    null => null,
  };

  Fields fields() => Fields._(next());
}

class _Codec extends StandardMessageCodec {
  const _Codec();

  /// Those before belong to the class above.
  static const _first = 128;

  @override
  void writeValue(WriteBuffer buffer, Object? value) {
    switch (value) {
      case int():
        super.writeValue(buffer, value.toDouble());
      case Enum():
        super.writeValue(buffer, value.name);
      case null || bool() || double() || String() || List() || Map():
        super.writeValue(buffer, value);
      default:
        final shape = _shapes.indexWhere((shape) => shape.fits(value));
        if (shape < 0) throw ArgumentError('${value.runtimeType}');
        buffer.putUint8(_first + shape);
        writeValue(buffer, _shapes[shape].write(value));
    }
  }

  @override
  Object? readValueOfType(int type, ReadBuffer buffer) {
    final shape = type - _first;
    if (shape < 0 || shape >= _shapes.length) {
      return super.readValueOfType(type, buffer);
    }
    return _shapes[shape]._read(Fields._(readValue(buffer)! as List<Object?>));
  }
}

class _Shape<T extends Object> {
  const _Shape(this._write, this._read);

  final List<Object?> Function(T) _write;
  final T Function(Fields) _read;

  bool fits(Object value) => value is T;

  List<Object?> write(Object value) => _write(value as T);
}

/// How each class travels: its fields, in the order in which they are read. Their place
/// here says which one it is.
final _shapes = <_Shape<Object>>[
  _Shape<ChatSummary>(
    (it) => [
      it.id,
      it.group,
      it.name,
      it.theirName,
      it.yourName,
      it.verified,
      it.company,
      it.state,
      it.blocked,
      it.mustWait,
      it.picture,
      it.unread,
      it.answered,
      it.mutedUntil,
      it.lasting,
      it.place,
      it.wallpaper,
      it.mentioned,
      it.revised,
      it.restored,
      it.last,
    ],
    (from) => ChatSummary(
      id: from.next(),
      group: from.next(),
      name: from.next(),
      theirName: from.next(),
      yourName: from.next(),
      verified: from.next(),
      company: from.next(),
      state: from.choice(ChatState.values),
      blocked: from.next(),
      mustWait: from.next(),
      picture: from.next(),
      unread: from.integer(),
      answered: from.next(),
      mutedUntil: from.maybeInteger(),
      lasting: from.integer(),
      place: from.choice(Place.values),
      wallpaper: from.next(),
      mentioned: from.next(),
      revised: from.next(),
      restored: from.next(),
      last: from.next(),
    ),
  ),
  _Shape<ChatMessage>(
    (it) => [
      it.number,
      it.known,
      it.quote,
      it.text,
      it.author,
      it.event,
      it.invite,
      it.file,
      it.poll,
      it.spent,
      it.later,
      it.deleted,
      it.edited,
      it.editableUntil,
      it.forwarded,
      it.mentions,
      it.mentionsYou,
      it.lasting,
      it.reactions,
      it.call,
      it.groupCall,
      it.outgoing,
      it.waiting,
      it.arrived,
      it.time,
    ],
    (from) => ChatMessage(
      number: from.integer(),
      known: from.next(),
      quote: from.next(),
      text: from.next(),
      author: from.next(),
      event: from.next(),
      invite: from.next(),
      file: from.next(),
      poll: from.next(),
      spent: from.next(),
      later: from.next(),
      deleted: from.next(),
      edited: from.next(),
      editableUntil: from.maybeInteger(),
      forwarded: from.next(),
      mentions: from.list(),
      mentionsYou: from.next(),
      lasting: from.integer(),
      reactions: from.list(),
      call: from.next(),
      groupCall: from.next(),
      outgoing: from.next(),
      waiting: from.next(),
      arrived: from.next(),
      time: from.integer(),
    ),
  ),
  _Shape<Poll>(
    (it) => [it.options, it.multiple, it.voters],
    (from) => Poll(
      options: from.list(),
      multiple: from.next(),
      voters: from.integer(),
    ),
  ),
  _Shape<PollOption>(
    (it) => [it.text, it.count, it.yours, it.people],
    (from) => PollOption(
      text: from.next(),
      count: from.integer(),
      yours: from.next(),
      people: from.list(),
    ),
  ),
  _Shape<Reaction>(
    (it) => [it.emoji, it.count, it.yours, it.people],
    (from) => Reaction(
      emoji: from.next(),
      count: from.integer(),
      yours: from.next(),
      people: from.list(),
    ),
  ),
  _Shape<GroupEvent>(
    (it) => [it.kind, it.person, it.aboutYou, it.name, it.lasting],
    (from) => GroupEvent(
      kind: from.choice(GroupEventKind.values),
      person: from.next(),
      aboutYou: from.next(),
      name: from.next(),
      lasting: from.integer(),
    ),
  ),
  _Shape<GroupInvite>(
    (it) => [it.group, it.name, it.open],
    (from) =>
        GroupInvite(group: from.next(), name: from.next(), open: from.next()),
  ),
  _Shape<ChatFile>(
    (it) => [
      it.message,
      it.kind,
      it.format,
      it.state,
      it.progress,
      it.width,
      it.height,
      it.duration,
      it.size,
      it.preview,
      it.once,
      it.name,
    ],
    (from) => ChatFile(
      message: from.integer(),
      kind: from.choice(FileKind.values),
      format: from.choice(FileFormat.values),
      state: from.choice(FileState.values),
      progress: from.next(),
      width: from.integer(),
      height: from.integer(),
      duration: from.integer(),
      size: from.integer(),
      preview: from.next(),
      once: from.maybeInteger(),
      name: from.next(),
    ),
  ),
  _Shape<PastCall>(
    (it) => [it.outcome, it.talked],
    (from) => PastCall(
      outcome: from.choice(CallOutcome.values),
      talked: from.integer(),
    ),
  ),
  _Shape<PastGroupCall>(
    (it) => [it.over, it.talked],
    (from) => PastGroupCall(over: from.next(), talked: from.integer()),
  ),
  _Shape<Company>(
    (it) => [it.domain, it.proven],
    (from) => Company(domain: from.next(), proven: from.next()),
  ),
  _Shape<CodeInfo>(
    (it) => [it.host, it.kind],
    (from) => CodeInfo(host: from.next(), kind: from.choice(CodeKind.values)),
  ),
  _Shape<ContactRequest>(
    (it) => [it.id, it.name, it.text, it.time, it.seen],
    (from) => ContactRequest(
      id: from.integer(),
      name: from.next(),
      text: from.next(),
      time: from.integer(),
      seen: from.next(),
    ),
  ),
  _Shape<DnsRecord>(
    (it) => [it.name, it.value],
    (from) => DnsRecord(name: from.next(), value: from.next()),
  ),
  _Shape<Draft>(
    (it) => [
      it.kind,
      it.format,
      it.width,
      it.height,
      it.duration,
      it.reduced,
      it.name,
      it.preview,
      it.data,
    ],
    (from) => Draft(
      kind: from.choice(FileKind.values),
      format: from.choice(FileFormat.values),
      width: from.integer(),
      height: from.integer(),
      duration: from.integer(),
      reduced: from.next(),
      name: from.next(),
      preview: from.next(),
      data: from.next(),
    ),
  ),
  _Shape<GroupInfo>(
    (it) => [
      it.members,
      it.invited,
      it.contacts,
      it.open,
      it.youAdmin,
      it.youCanAdd,
      it.changing,
    ],
    (from) => GroupInfo(
      members: from.list(),
      invited: from.list(),
      contacts: from.list(),
      open: from.next(),
      youAdmin: from.next(),
      youCanAdd: from.next(),
      changing: from.next(),
    ),
  ),
  _Shape<GroupMember>(
    (it) => [
      it.id,
      it.name,
      it.theirName,
      it.mention,
      it.known,
      it.verified,
      it.you,
      it.admin,
    ],
    (from) => GroupMember(
      id: from.next(),
      name: from.next(),
      theirName: from.next(),
      mention: from.next(),
      known: from.next(),
      verified: from.next(),
      you: from.next(),
      admin: from.next(),
    ),
  ),
  _Shape<FoundMessage>(
    (it) => [it.chat, it.message],
    (from) => FoundMessage(chat: from.next(), message: from.next()),
  ),
  _Shape<GroupGuest>(
    (it) => [it.chat, it.name],
    (from) => GroupGuest(chat: from.next(), name: from.next()),
  ),
  _Shape<QrCode>(
    (it) => [it.size, it.border, it.squares],
    (from) => QrCode(
      size: from.integer(),
      border: from.integer(),
      squares: from.next(),
    ),
  ),
  _Shape<NicknameInfo>(
    (it) => [it.name, it.host, it.here, it.lost],
    (from) => NicknameInfo(
      name: from.next(),
      host: from.next(),
      here: from.next(),
      lost: from.next(),
    ),
  ),
  _Shape<SearchResult>(
    (it) => [it.name, it.found, it.silent],
    (from) => SearchResult(
      name: from.next(),
      found: from.list(),
      silent: from.list(),
    ),
  ),
  _Shape<FoundPerson>(
    (it) => [it.host, it.code, it.own, it.chat],
    (from) => FoundPerson(
      host: from.next(),
      code: from.next(),
      own: from.next(),
      chat: from.next(),
    ),
  ),
  _Shape<SilentRelay>(
    (it) => [it.host, it.problem],
    (from) =>
        SilentRelay(host: from.next(), problem: from.choice(Problem.values)),
  ),
  _Shape<SafetyCodes>(
    (it) => [it.yours, it.theirs, it.devices],
    (from) => SafetyCodes(
      yours: from.next(),
      theirs: from.next(),
      devices: from.integer(),
    ),
  ),
  _Shape<Sticker>(
    (it) => [it.id, it.width, it.height],
    (from) => Sticker(
      id: from.integer(),
      width: from.integer(),
      height: from.integer(),
    ),
  ),
  _Shape<Quote>(
    (it) => [it.number, it.author, it.outgoing, it.text, it.file, it.once],
    (from) => Quote(
      number: from.maybeInteger(),
      author: from.next(),
      outgoing: from.next(),
      text: from.next(),
      file: from.maybeChoice(FileKind.values),
      once: from.next(),
    ),
  ),
  _Shape<Profile>(
    (it) => [it.name, it.picture, it.receipts],
    (from) =>
        Profile(name: from.next(), picture: from.next(), receipts: from.next()),
  ),
  _Shape<Revised>(
    (it) => [it.count, it.last],
    (from) => Revised(count: from.integer(), last: from.integer()),
  ),
  _Shape<KnownRelay>(
    (it) => [it.address, it.host, it.chats, it.global],
    (from) => KnownRelay(
      address: from.next(),
      host: from.next(),
      chats: from.integer(),
      global: from.next(),
    ),
  ),
  _Shape<Wallpaper>(
    (it) => [it.design, it.photo],
    (from) => Wallpaper(design: from.next(), photo: from.next()),
  ),
];
