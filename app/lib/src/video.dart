import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'rust/api.dart';

/// The camera of this device, and the places where the others are seen. The other side
/// is `Video.kt` on Android and `video.cc` on Linux. The pictures themselves do not pass
/// through here.
class VideoDevice {
  static const _channel = MethodChannel('im.tacita.app/video');

  /// Called with the size of the pictures, when it is known or changes, and when the camera
  /// stops working.
  void listen({
    required void Function(Size size) onFilmed,
    required void Function(int lane, Size size) onSeen,
    required VoidCallback onBroken,
  }) => _channel.setMethodCallHandler((call) async {
    switch (call.method) {
      case 'filmed':
        onFilmed(_size(call.arguments));
      case 'seen':
        final lane = (call.arguments as Map)['lane'] as int;
        onSeen(lane, _size(call.arguments));
      case 'broken':
        onBroken();
    }
  });

  static Size _size(Object? arguments) => switch (arguments) {
    {'width': final int width, 'height': final int height} => Size(
      width.toDouble(),
      height.toDouble(),
    ),
    _ => Size.zero,
  };

  /// Whether the camera can be used. Asks the first time.
  Future<bool> allow() async =>
      await _channel.invokeMethod<bool>('allow') ?? false;

  /// Opens the camera, also in place of the other one. Returns the texture where it is
  /// drawn, or null if it cannot be opened.
  Future<int?> film({required bool front}) =>
      _channel.invokeMethod('film', {'front': front});

  Future<void> stop() => _channel.invokeMethod('stop');

  /// Draws what arrives in a lane: see [Tacita.lookAtCall]. Returns the texture, or null if
  /// it cannot.
  Future<int?> look(int lane) => _channel.invokeMethod('look', lane);

  Future<void> lookAway(int lane) => _channel.invokeMethod('lookAway', lane);
}

/// What a camera sees.
@immutable
class Shot {
  const Shot(this.texture, {this.size = Size.zero, this.front = false});

  final int texture;

  /// Empty until the first picture.
  final Size size;

  /// It looks at whoever holds the device, who expects a mirror.
  final bool front;

  Shot _of(Size size) => Shot(texture, size: size, front: front);
}

enum VideoTrouble {
  /// The camera is missing, forbidden or in use.
  camera,

  /// The other app does not know what pictures are.
  oldApp,

  /// Neither does the relay, for groups.
  oldRelay,

  /// Too many others in the group are on.
  tooMany,
}

/// The cameras of a call. It only follows: what the call does is told by `Calls`.
class CallVideo extends ChangeNotifier {
  CallVideo(this._tacita, this._device) {
    _device?.listen(
      onFilmed: (size) {
        _ownSize = size;
        own = own?._of(size);
        notifyListeners();
      },
      onSeen: (lane, size) {
        _sizes[lane] = size;
        for (final MapEntry(key: person, value: it) in _lanes.entries) {
          if (it != lane) continue;
          if (others[person] case final shot?) others[person] = shot._of(size);
        }
        notifyListeners();
      },
      onBroken: () => _fail(VideoTrouble.camera),
    );
  }

  /// How long to wait for the other app to say that it can receive pictures.
  static const _patience = Duration(seconds: 5);

  final Tacita _tacita;
  final VideoDevice? _device;

  /// What this person shows, and what they see of the other.
  Shot? own;

  /// By [CallPerson.id], or by [pair] in a call between two.
  final others = <String, Shot>{};
  static const pair = '';

  /// Where the pictures of each arrive.
  final _lanes = <String, int>{};
  static int _lastLane = 0;

  /// The first picture may come before the answer that names its texture.
  Size _ownSize = Size.zero;
  final _sizes = <int, Size>{};

  /// Whether the person wants to be seen. The camera is closed anyway while the call is not
  /// on the screen.
  bool wanted = false;
  bool _front = true;
  VideoTrouble? trouble;

  CallInfo? _call;
  bool _visible = false;
  Timer? _waiting;
  bool _disposed = false;

  /// Changes are followed one at a time, in order. A camera that is slow to open does not
  /// hold up the other person's.
  Future<void> _filming = Future.value();
  Future<void> _looking = Future.value();

  /// Whether there is something to see.
  bool get on => own != null || others.isNotEmpty;

  /// Whether the camera can be turned on or off now.
  bool get possible => _mayFilm;

  /// Asks for the camera, if it was never done.
  Future<bool> allow() async => await _device?.allow() ?? false;

  /// A new call.
  void begin({required bool films}) {
    wanted = films;
    _front = true;
    trouble = null;
  }

  /// The call has changed. `visible` is whether it is on the screen.
  void follow(CallInfo? call, {required bool visible}) {
    _call = call;
    _visible = visible;
    if (call?.phase == CallPhase.talking) {
      _waiting ??= Timer(_patience, _settle);
    } else {
      _waiting?.cancel();
      _waiting = null;
    }
    _settle();
  }

  Future<void> setWanted(bool on) async {
    final call = _call;
    if (on && !await allow()) return _fail(VideoTrouble.camera);
    // Android may have asked for a long time.
    if (call?.chat != _call?.chat) return;
    trouble = null;
    wanted = on;
    notifyListeners();
    _settle();
  }

  /// From the camera in front to the one behind, or back.
  void turn() {
    _front = !_front;
    _settle();
  }

  bool get _mayFilm => switch (_call) {
    CallInfo(phase: CallPhase.talking, people: _?, :final noCamera) =>
      noCamera == null,
    CallInfo(phase: CallPhase.talking, :final sees) =>
      sees || (_waiting?.isActive ?? false),
    // They will see it as soon as they answer.
    CallInfo(phase: CallPhase.reaching || CallPhase.ringing, :final outgoing) =>
      outgoing,
    _ => false,
  };

  /// Whose camera can be seen.
  Iterable<String> get _onCamera => switch (_call) {
    CallInfo(phase: CallPhase.talking, :final people?) =>
      people.where((person) => person.films).map((person) => person.id),
    CallInfo(phase: CallPhase.talking, films: true) => const [pair],
    _ => const [],
  };

  void _fail(VideoTrouble why) {
    if (_disposed) return;
    trouble = why;
    wanted = false;
    notifyListeners();
    _settle();
  }

  void _settle() {
    _filming = _filming.then((_) => _try(_film));
    _looking = _looking.then((_) => _try(_look));
  }

  Future<void> _try(Future<void> Function() change) async {
    if (_disposed) return;
    try {
      await change();
    } catch (error, stack) {
      // The voice goes on.
      FlutterError.reportError(
        FlutterErrorDetails(exception: error, stack: stack, library: 'tacita'),
      );
    }
    if (!_disposed) notifyListeners();
  }

  Future<void> _film() async {
    final talking = _call?.phase == CallPhase.talking;
    if (wanted && talking && !_mayFilm) {
      wanted = false;
      trouble = switch (_call?.noCamera) {
        NoCamera.tooMany => VideoTrouble.tooMany,
        NoCamera.oldRelay => VideoTrouble.oldRelay,
        null => VideoTrouble.oldApp,
      };
    }
    final front = _front;
    if (!wanted || !_visible || !_mayFilm) {
      if (own == null) return;
      own = null;
      notifyListeners();
      await _tacita.filmCall(filming: false);
      await _device?.stop();
    } else if (own?.front != front) {
      _ownSize = Size.zero;
      final texture = await _device?.film(front: front);
      own = texture == null
          ? null
          : Shot(texture, size: _ownSize, front: front);
      if (texture == null) {
        wanted = false;
        trouble = VideoTrouble.camera;
      }
      await _tacita.filmCall(filming: own != null);
    }
  }

  Future<void> _look() async {
    final filming = _visible ? _onCamera.toSet() : const <String>{};
    for (final person in _lanes.keys.toSet().difference(filming)) {
      final lane = _lanes.remove(person)!;
      _sizes.remove(lane);
      if (others.remove(person) != null) notifyListeners();
      await _tacita.lookAway(lane: lane);
      await _device?.lookAway(lane);
    }
    for (final person in filming.difference(_lanes.keys.toSet())) {
      final lane = ++_lastLane;
      final texture = await _device?.look(lane);
      if (texture == null) continue;
      _lanes[person] = lane;
      others[person] = Shot(texture, size: _sizes[lane] ?? Size.zero);
      notifyListeners();
      await _tacita.lookAtCall(
        person: person == pair ? null : person,
        lane: lane,
      );
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _waiting?.cancel();
    super.dispose();
  }
}
