import 'dart:async';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

/// A voice just recorded.
class Recording {
  const Recording(this.data, this.levels, this.duration);

  final Uint8List data;

  /// How loud it was at each [Recorder.interval], from 0 to 255.
  final Uint8List levels;
  final Duration duration;
}

/// Records voices. The other side is `Recorder.kt` on Android and `recorder.cc` on Linux.
class Recorder extends ChangeNotifier {
  Recorder() {
    _channel.setMethodCallHandler((call) async {
      if (call.method != 'level' || !_recording) return;
      _levels.add(_scale(call.arguments as double));
      notifyListeners();
    });
  }

  static const _channel = MethodChannel('im.tacita.app/recorder');

  /// How often a level arrives: the same as on the other side.
  static const interval = Duration(milliseconds: 100);

  /// So that it always fits in what is fetched without asking.
  static const longest = Duration(minutes: 15);

  final _levels = <int>[];
  bool _recording = false;

  bool get recording => _recording;
  List<int> get levels => _levels;
  Duration get duration => interval * _levels.length;

  /// Asks for permission the first time. False if it is refused, or if there is no
  /// microphone.
  Future<bool> start() async {
    if (_recording) return true;
    _levels.clear();
    _recording = await _channel.invokeMethod<bool>('start') ?? false;
    notifyListeners();
    return _recording;
  }

  /// Ends the recording. Null if nothing was heard.
  Future<Recording?> finish() async {
    if (!_recording) return null;
    _recording = false;
    final recording = (Uint8List.fromList(_levels), duration);
    notifyListeners();
    final data = await _channel.invokeMethod<Uint8List>('finish');
    if (data == null || data.isEmpty || recording.$1.isEmpty) return null;
    return Recording(data, recording.$1, recording.$2);
  }

  /// From the strength of the sound, between 0 and 1, to what the ear perceives.
  static int _scale(double strength) {
    const quietest = -50.0;
    final decibels = strength <= 0 ? quietest : 20 * log(strength) / ln10;
    return ((1 - decibels / quietest) * 255).round().clamp(0, 255);
  }
}
