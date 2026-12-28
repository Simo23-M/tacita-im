import 'dart:async';

import 'package:flutter/foundation.dart';

import '../journal.dart';
import 'remote.dart';

/// What a packet brings: see `browser/src/page.rs`, which has the same numbers.
enum Brought { nothing, reply, linked, message }

/// This end of the encrypted channel, which runs the same Rust code as the device.
abstract interface class Channel {
  /// What the device must read in order to come.
  String get code;

  /// The same as a QR code: its side, and its squares row by row.
  (int, Uint8List) get squares;

  /// Where the two meet on the relay.
  String get room;

  /// Begins again, and returns what to send.
  Uint8List enter();

  /// What it returns, unless it is a message, must be sent back.
  (Brought, Uint8List) receive(Uint8List packet);

  /// The packets of a message.
  List<Uint8List> seal(Uint8List message);
}

/// A connection to a room of the relay.
abstract interface class Line {
  /// Ends when the connection does, or if it cannot begin.
  Stream<Uint8List> get packets;

  /// Completes once packets can be sent. Never, if that does not happen.
  Future<void> get ready;

  void send(Uint8List packet);
  void close();
}

enum PageStatus {
  starting,

  /// The relay does not answer.
  unreachable,

  /// The code is on the screen.
  waiting,

  /// The chats are on the screen, also while the device is away.
  open,
  ended,

  /// The app on the device is older or newer than this page.
  otherVersion,
}

/// The connection of a page to the device whose chats it shows, from the code to the end.
class PageLink extends ChangeNotifier {
  PageLink({required this.open, required this.connect}) {
    unawaited(_start());
  }

  final Future<Channel> Function() open;
  final Line Function(String room) connect;

  static const _pause = Duration(seconds: 1);
  static const _longestPause = Duration(seconds: 30);

  /// How often to ask the device whether it is there. Pages that nobody looks at are
  /// slowed down by the browser to once a minute, which is still enough for the device.
  static const _every = Duration(seconds: 20);
  static const _patience = Duration(seconds: 10);

  PageStatus status = PageStatus.starting;
  Channel? channel;

  /// The chats of the device, which stay the same when it comes back.
  late RemoteTacita tacita;

  Line? _line;
  var _nextPause = _pause;
  Timer? _again;
  Timer? _checking;
  bool _asking = false;
  bool _disposed = false;

  bool get _over =>
      _disposed ||
      status == PageStatus.ended ||
      status == PageStatus.otherVersion;

  Future<void> _start() async {
    tacita = RemoteTacita(_say, onBye: () => _end(PageStatus.ended));
    try {
      channel = await open();
    } catch (error, stack) {
      journal.note(error, stack);
      if (_disposed) return;
      _set(PageStatus.unreachable);
      _again = Timer(_wait(), () => unawaited(_start()));
      return;
    }
    if (!_disposed) await _meet();
  }

  /// Longer each time.
  Duration _wait() {
    final wait = _nextPause;
    _nextPause *= 2;
    if (_nextPause > _longestPause) _nextPause = _longestPause;
    return wait;
  }

  Future<void> _meet() async {
    final channel = this.channel!;
    final line = _line = connect(channel.room);
    unawaited(
      line.ready.then((_) {
        if (line != _line) return;
        _nextPause = _pause;
        if (status != PageStatus.open) _set(PageStatus.waiting);
        line.send(channel.enter());
      }),
    );
    await for (final packet in line.packets) {
      if (line != _line) return;
      _receive(channel, line, packet);
    }
    if (line != _line) return;
    _lost();
  }

  void _receive(Channel channel, Line line, Uint8List packet) {
    final Brought brought;
    final Uint8List bytes;
    try {
      (brought, bytes) = channel.receive(packet);
    } catch (error, stack) {
      // Something was lost or altered on the way.
      journal.note(error, stack);
      tacita.lost();
      return line.send(channel.enter());
    }
    switch (brought) {
      case Brought.nothing:
        break;
      case Brought.reply:
        // The device begins again.
        tacita.lost();
        line.send(bytes);
      case Brought.linked:
        line.send(bytes);
      case Brought.message:
        try {
          tacita.receive(bytes);
        } on OtherVersion {
          _end(PageStatus.otherVersion);
        } catch (error, stack) {
          journal.note(error, stack);
        }
        if (tacita.linked && status != PageStatus.open) {
          _set(PageStatus.open);
          _checking = Timer.periodic(_every, (_) => unawaited(_check()));
        }
    }
  }

  void _say(Uint8List message) {
    final packets = channel?.seal(message) ?? const [];
    packets.forEach(_line!.send);
  }

  /// A connection can be dead without anyone knowing.
  Future<void> _check() async {
    if (_asking || !tacita.linked) return;
    _asking = true;
    try {
      await tacita.here().timeout(_patience);
    } on TimeoutException {
      if (!_over) _lost();
    } finally {
      _asking = false;
    }
  }

  void _lost() {
    _close();
    tacita.lost();
    if (status != PageStatus.open) _set(PageStatus.unreachable);
    _again = Timer(_wait(), () => unawaited(_meet()));
  }

  void _close() {
    final line = _line;
    _line = null;
    line?.close();
  }

  void _end(PageStatus status) {
    if (_over) return;
    _again?.cancel();
    _checking?.cancel();
    _close();
    _set(status);
  }

  void _set(PageStatus status) {
    this.status = status;
    notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    _again?.cancel();
    _checking?.cancel();
    _close();
    super.dispose();
  }
}
