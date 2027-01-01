import 'dart:async';
import 'dart:js_interop';
import 'dart:ui_web' as ui_web;

import 'package:flutter/services.dart';
import 'package:flutter_web_plugins/flutter_web_plugins.dart';
import 'package:web/web.dart' as web;

import '../player.dart';

/// What `Bridge.kt` and `system.cc` are for the other systems: the other side of `System`
/// and `Player` in a page. The rest, such as calls, is answered with nothing.
void servePage() {
  for (final name in ['calls', 'recorder', 'video']) {
    _channel(name).setMethodCallHandler((_) async => null);
  }
  _channel('system').setMethodCallHandler(_answer);
  _PagePlayer().serve();
}

MethodChannel _channel(String name) => MethodChannel(
  'im.tacita.app/$name',
  const StandardMethodCodec(),
  webPluginRegistrar,
);

/// The most that a message can carry.
const _most = 64 * 1024 * 1024;

Future<Object?> _answer(MethodCall call) async {
  switch (call.method) {
    case 'openLink':
      web.HTMLAnchorElement()
        ..href = call.arguments as String
        ..target = '_blank'
        // The other page can learn nothing about this one, or change it.
        ..rel = 'noopener noreferrer'
        ..click();
      return true;
    case 'describe':
      return web.window.navigator.userAgent;
    // Videos must be made smaller first, which only the device can do.
    case 'pick':
      return (await _choose('image/*'))?.data;
    case 'pickFile':
      final file = await _choose('');
      return file == null ? null : {'name': file.name, 'data': file.data};
    case 'saveFile':
      final arguments = call.arguments as Map;
      _save(arguments['name'] as String, arguments['data'] as Uint8List);
      return true;
    // Whoever looks at the page sees the news, and the device rings by itself.
    case 'status' || 'turnOn' || 'turnOff' || 'asked':
      return {'on': false, 'allowed': false, 'battery': true};
    default:
      return null;
  }
}

/// Asks for a file of a type, or of any.
Future<({String name, Uint8List data})?> _choose(String type) async {
  final chosen = Completer<web.File?>();
  final input = web.HTMLInputElement()
    ..type = 'file'
    ..accept = type;
  void choose() {
    if (!chosen.isCompleted) chosen.complete(input.files?.item(0));
  }

  input
    ..onchange = ((web.Event _) => choose()).toJS
    ..addEventListener('cancel', ((web.Event _) => choose()).toJS)
    ..click();
  final file = await chosen.future;
  if (file == null) return null;
  if (file.size > _most) throw PlatformException(code: 'too-large');
  final data = (await file.arrayBuffer().toDart).toDart.asUint8List();
  return (name: file.name, data: data);
}

String _url(Uint8List data, String type) => web.URL.createObjectURL(
  web.Blob([data.toJS].toJS, web.BlobPropertyBag(type: type)),
);

/// Never with its own type, so that no browser shows it as a page.
void _save(String name, Uint8List data) {
  final url = _url(data, 'application/octet-stream');
  web.HTMLAnchorElement()
    ..href = url
    ..download = name
    ..click();
  // The browser has begun to read it by then.
  Timer(const Duration(minutes: 1), () => web.URL.revokeObjectURL(url));
}

/// Plays with what the browser has, in the browser's own sandbox.
class _PagePlayer {
  final _dart = _channel('player');
  web.HTMLMediaElement? _element;
  Timer? _clock;

  /// Grows with each video, because each has its own element.
  int _videos = 0;

  void serve() {
    ui_web.platformViewRegistry.registerViewFactory(
      videoElement,
      (int _) => _element ?? web.HTMLDivElement(),
    );
    _dart.setMethodCallHandler((call) async {
      switch (call.method) {
        case 'play':
          return _play(call.arguments as Uint8List);
        case 'pause':
          _element?.pause();
        case 'resume':
          await _element?.play().toDart;
        case 'seek':
          _element?.currentTime = (call.arguments as int) / 1000;
        case 'stop':
          _stop();
      }
      return null;
    });
  }

  Future<Map<String, int>> _play(Uint8List data) async {
    _stop();
    // Voices are Opus, in the container of Ogg.
    final isVoice = String.fromCharCodes(data.take(4)) == 'OggS';
    final web.HTMLMediaElement element = isVoice
        ? web.HTMLAudioElement()
        : (web.HTMLVideoElement()
            ..playsInline = true
            ..style.width = '100%'
            ..style.height = '100%');
    _element = element;
    final ready = Completer<void>();
    element
      ..onloadedmetadata = ((web.Event _) {
        if (!ready.isCompleted) ready.complete();
      }).toJS
      ..onerror = ((JSAny? _) {
        if (!ready.isCompleted) {
          ready.completeError(PlatformException(code: 'unreadable'));
        }
      }).toJS
      ..onended = ((web.Event _) => _tell('ended')).toJS
      ..src = _url(data, isVoice ? 'audio/ogg' : 'video/mp4');
    try {
      await ready.future;
      await element.play().toDart;
    } catch (_) {
      if (_element == element) _stop();
      throw PlatformException(code: 'unreadable');
    }
    if (_element == element) {
      _clock = Timer.periodic(
        const Duration(milliseconds: 100),
        (_) => _tell('position', _milliseconds(element.currentTime)),
      );
    }
    return {
      'duration': _milliseconds(element.duration),
      if (!isVoice) 'texture': ++_videos,
    };
  }

  /// Not every file says how long it is.
  int _milliseconds(double seconds) =>
      seconds.isFinite ? (seconds * 1000).round() : 0;

  void _tell(String method, [Object? argument]) =>
      unawaited(_dart.invokeMethod(method, argument));

  void _stop() {
    _clock?.cancel();
    final element = _element;
    _element = null;
    if (element == null) return;
    element
      ..onended = null
      ..onerror = null
      ..pause();
    web.URL.revokeObjectURL(element.src);
    element.removeAttribute('src');
    element.remove();
  }
}
