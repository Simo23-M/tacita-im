import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'rust/api.dart';

/// What can go wrong with voices and videos, besides what the core knows.
enum MediaProblem { cannotPlay, badVideo, noMicrophone, noCamera }

/// Plays voices and videos, one at a time and always from memory: a file would stay on the
/// disk without encryption. The other side is `Player.kt` on Android and `player.cc` on
/// Linux.
///
/// It uses the decoders of the system, which are where attackers look for mistakes. So
/// nothing that arrives reaches it until the person asks.
class Player extends ChangeNotifier {
  Player() {
    _channel.setMethodCallHandler((call) async {
      switch (call.method) {
        case 'position':
          position = Duration(milliseconds: call.arguments as int);
          notifyListeners();
        case 'ended':
          await stop();
      }
    });
  }

  static const _channel = MethodChannel('im.tacita.app/player');

  Object? _playing;
  bool _paused = false;

  /// What is playing or paused, as given to [play].
  Object? get playing => _playing;

  /// Whether something is being heard or seen right now.
  bool get running => _playing != null && !_paused;

  Duration position = Duration.zero;
  Duration duration = Duration.zero;

  /// Where a video is drawn. Null for a voice, and until it is ready.
  VideoTexture? texture;

  /// Plays from the start, or goes on if it was paused. `what` is anything that says which
  /// one it is.
  Future<void> play(Object what, Future<Uint8List> Function() read) async {
    if (what == _playing) {
      _paused = false;
      notifyListeners();
      return _channel.invokeMethod('resume');
    }
    await stop();
    _playing = what;
    notifyListeners();
    try {
      final data = await read();
      // Perhaps something else has started in the meantime.
      if (_playing != what) return;
      final opened = await _channel.invokeMapMethod<String, int>('play', data);
      if (_playing != what) return;
      duration = Duration(milliseconds: opened!['duration']!);
      texture = switch (opened['texture']) {
        final id? => VideoTexture(id, opened['turns'] ?? 0),
        null => null,
      };
      notifyListeners();
      // Asked while it was not ready yet.
      if (_paused) await _channel.invokeMethod('pause');
    } catch (error) {
      if (_playing == what) await stop();
      throw error is PlatformException ? MediaProblem.cannotPlay : error;
    }
  }

  Future<void> pause() async {
    if (!running) return;
    _paused = true;
    notifyListeners();
    await _channel.invokeMethod('pause');
  }

  Future<void> seek(Duration to) async {
    position = to;
    notifyListeners();
    await _channel.invokeMethod('seek', to.inMilliseconds);
  }

  Future<void> stop() async {
    if (_playing == null) return;
    _playing = null;
    _paused = false;
    texture = null;
    position = duration = Duration.zero;
    notifyListeners();
    await _channel.invokeMethod('stop');
  }

  /// Reads one moment of a video of this device's owner, and how long it lasts.
  Future<(Picture, Duration)> probe(Uint8List data) async {
    await stop();
    try {
      final found = (await _channel.invokeMapMethod<String, Object?>(
        'probe',
        data,
      ))!;
      final moment = Picture(
        width: found['width']! as int,
        height: found['height']! as int,
        pixels: found['pixels']! as Uint8List,
      );
      return (moment, Duration(milliseconds: found['duration']! as int));
    } on PlatformException {
      throw MediaProblem.badVideo;
    }
  }
}

/// Where a page shows the video that is playing.
const videoElement = 'tacita-video';

class VideoTexture {
  const VideoTexture(this.id, this.turns);

  final int id;

  /// Quarters of a turn, clockwise, to put it straight.
  final int turns;
}
