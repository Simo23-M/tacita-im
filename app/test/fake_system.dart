import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:tacita/src/system.dart';

/// Answers as `Bridge.kt` and `system.cc` do.
class FakeSystem {
  static const _name = 'im.tacita.app/system';

  bool on = false;
  bool allowed = true;
  bool battery = true;

  /// Whether the system shows a fixed notice, and how many times its settings were opened.
  bool notice = false;
  int noticeSettings = 0;

  /// Whether the person was asked if they want notifications. Null is a system that does not
  /// say, as Linux.
  bool? asked;

  /// Whether the screen is out of screenshots.
  bool hidden = false;
  String? opened;

  /// The contact that will be chosen.
  String? contact;

  /// The picture that will be chosen, or the problem met.
  Uint8List? picture;
  String? failure;

  /// The name and the content of the file that will be chosen.
  Map<String, Object>? file;

  bool? askedForVideo;

  /// Whether the person chooses where to put a file, or changes their mind.
  bool saves = true;
  final saved = <String, Uint8List>{};
  final savedCopies = <String>[];
  int droppedCopies = 0;

  /// Whether the phone can recognise who holds it, and whether it is its owner.
  bool recognises = false;
  bool owner = true;
  int asks = 0;

  /// Unread messages in the notification of each chat.
  final shown = <String, int>{};

  final names = <String, String>{};

  /// The chats whose notification says that a call was missed.
  final missed = <String>{};

  /// The chats whose notification says that something was edited.
  final edited = <String>{};

  /// The pages opened in the browser.
  final links = <Uri>[];
  bool hasBrowser = true;

  /// The texts passed to other apps.
  final shared = <String>[];

  /// Title and body of the latest notification, where Dart chooses them.
  (String, String)? text;

  /// How many times the phone has rung.
  int alerts = 0;
  int batteryRequests = 0;

  System attach(WidgetTester tester) {
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel(_name),
      _handle,
    );
    media.attach(tester);
    calls.attach(tester);
    video.attach(tester);
    return System();
  }

  final media = FakeMedia();
  final calls = FakeCalls();
  final video = FakeVideo();

  /// Calls Dart from the system's side.
  Future<void> call(WidgetTester tester, String method) async {
    await _call(tester, _name, method);
    await tester.pumpAndSettle();
  }

  Future<Object?> _handle(MethodCall call) async {
    switch (call.method) {
      case 'share':
        shared.add(call.arguments as String);
        return null;
      case 'openLink':
        links.add(Uri.parse(call.arguments as String));
        return hasBrowser;
      case 'describe':
        return 'Fake phone, Android 16';
      case 'canRecognise':
        return recognises;
      case 'recognise':
        asks++;
        return owner;
      case 'pickContact':
        return contact;
      case 'pick':
        askedForVideo = call.arguments['video'] as bool;
        if (failure case final code?) throw PlatformException(code: code);
        return picture;
      case 'pickFile':
        if (failure case final code?) throw PlatformException(code: code);
        return file;
      case 'saveFile':
        if (saves) {
          saved[call.arguments['name'] as String] =
              call.arguments['data'] as Uint8List;
        }
        return saves;
      case 'copyPath':
        return '/copy';
      case 'saveCopy':
        if (saves) savedCopies.add(call.arguments as String);
        return saves;
      case 'pickCopy':
        return saves;
      case 'dropCopy':
        droppedCopies++;
        return null;
      case 'takeOpened':
        final chat = opened;
        opened = null;
        return chat;
      case 'turnOn':
        on = allowed;
      case 'asked':
        asked = true;
      case 'hideFromCapture':
        hidden = call.arguments as bool;
        return null;
      case 'turnOff':
        on = false;
      case 'allowBattery':
        batteryRequests++;
        return null;
      case 'noticeSettings':
        noticeSettings++;
        return null;
      case 'notify':
        shown[call.arguments['chat'] as String] =
            call.arguments['count'] as int;
        names[call.arguments['chat'] as String] =
            call.arguments['name'] as String;
        if (call.arguments case {
          'title': final String title,
          'body': final String body,
        }) {
          text = (title, body);
        }
        final chat = call.arguments['chat'] as String;
        final news = call.arguments['news'] as String;
        (news == 'missedCall' ? missed.add : missed.remove)(chat);
        (news == 'edits' ? edited.add : edited.remove)(chat);
        if (call.arguments['alert'] as bool) alerts++;
        return null;
      case 'cancel':
        shown.remove(call.arguments);
        return null;
      case 'status':
        break;
      default:
        return null;
    }
    return {
      'on': on,
      'allowed': allowed,
      'battery': battery,
      'asked': ?asked,
      'notice': notice,
    };
  }
}

Future<void> _call(
  WidgetTester tester,
  String channel,
  String method, [
  Object? arguments,
]) => tester.binding.defaultBinaryMessenger.handlePlatformMessage(
  channel,
  const StandardMethodCodec().encodeMethodCall(MethodCall(method, arguments)),
  (_) {},
);

/// Answers as `Player.kt`, `Recorder.kt` and their Linux versions do.
class FakeMedia {
  static const _player = 'im.tacita.app/player';
  static const _recorder = 'im.tacita.app/recorder';

  bool microphone = true;

  /// Whether what is played or probed can be read.
  bool readable = true;

  /// What is on the other side now.
  Uint8List? playing;
  bool paused = false;
  bool recording = false;
  int? soughtTo;

  void attach(WidgetTester tester) {
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(const MethodChannel(_player), _play);
    messenger.setMockMethodCallHandler(const MethodChannel(_recorder), _record);
  }

  Future<void> position(WidgetTester tester, int milliseconds) =>
      _call(tester, _player, 'position', milliseconds);

  Future<void> end(WidgetTester tester) => _call(tester, _player, 'ended');

  Future<void> level(WidgetTester tester, double strength) =>
      _call(tester, _recorder, 'level', strength);

  Future<Object?> _play(MethodCall call) async {
    switch (call.method) {
      case 'play' || 'probe' when !readable:
        throw PlatformException(code: 'unreadable');
      case 'play':
        playing = call.arguments as Uint8List;
        paused = false;
        return {'duration': 4000, 'texture': 3, 'turns': 1};
      case 'probe':
        return {
          'duration': 4000,
          'width': 90,
          'height': 160,
          'pixels': Uint8List(90 * 160 * 4),
        };
      case 'pause' || 'resume':
        paused = call.method == 'pause';
      case 'seek':
        soughtTo = call.arguments as int;
      case 'stop':
        playing = null;
    }
    return null;
  }

  Future<Object?> _record(MethodCall call) async {
    if (call.method == 'start') return recording = microphone;
    if (!recording) return null;
    recording = false;
    return Uint8List.fromList([1, 2, 3]);
  }
}

/// Answers as `Calls.kt` and `calls.cc` do.
class FakeCalls {
  static const _name = 'im.tacita.app/calls';

  /// Whether the person allows the microphone, and whether it then opens.
  bool allowed = true;
  bool microphone = true;

  /// What the device fails to do.
  String? broken;

  /// If present, the person thinks about it until it completes.
  Completer<void>? asking;

  /// Whether the person unlocks the phone when asked.
  bool unlocks = true;

  /// What the device is doing: nothing, `ring`, `start` or `talk`.
  String? doing;

  /// Who is calling, if it is told outside of the app.
  String? notice;
  bool loud = false;
  bool covers = false;

  /// Whether what the camera sees is on the screen.
  bool watched = false;

  /// Whether the last call that has rung is a video call.
  bool? withVideo;
  int watches = 0;

  /// Everything that was asked, except what is told again without a change.
  final asked = <String>[];

  void attach(WidgetTester tester) => tester.binding.defaultBinaryMessenger
      .setMockMethodCallHandler(const MethodChannel(_name), _handle);

  /// A button of the notification.
  Future<void> press(WidgetTester tester, String button) async {
    await _call(tester, _name, button);
    await tester.pump();
  }

  Future<Object?> _handle(MethodCall call) async {
    if (asked.lastOrNull != call.method) asked.add(call.method);
    if (call.method == broken) throw PlatformException(code: 'broken');
    switch (call.method) {
      case 'allow':
        await asking?.future;
        return allowed;
      case 'unlock':
        return unlocks;
      case 'ring':
        doing = 'ring';
        withVideo = call.arguments['video'] as bool;
        notice = call.arguments['notice'] as bool
            ? call.arguments['name'] as String
            : null;
      case 'start':
        doing = 'start';
        notice = null;
      case 'talk':
        if (microphone) doing = 'talk';
        return microphone;
      case 'loud':
        loud = call.arguments as bool;
      case 'watch':
        watched = call.arguments as bool;
        watches++;
      case 'stop':
        doing = null;
        notice = null;
      case 'cover':
        covers = call.arguments as bool;
    }
    return null;
  }
}

/// Answers as `Video.kt` and `video.cc` do.
class FakeVideo {
  static const _name = 'im.tacita.app/video';

  /// Whether the person allows the camera, and whether it then opens.
  bool allowed = true;
  bool camera = true;

  /// Until when the person is deciding, and the camera is opening.
  Completer<void>? asking;
  Completer<void>? opening;

  /// The first picture comes before anything else.
  bool early = false;

  /// Which camera is open: `front` or `back`.
  String? filming;

  /// Where what arrives is being drawn.
  final lanes = <int>[];
  bool get looking => lanes.isNotEmpty;

  late WidgetTester _tester;

  void attach(WidgetTester tester) {
    _tester = tester;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel(_name),
      _handle,
    );
  }

  /// The first picture, of this camera (`filmed`) or of another (`seen`), the last to be
  /// looked at unless `lane` says which.
  Future<void> show(
    WidgetTester tester,
    String what,
    Size size, {
    int? lane,
  }) async {
    await _call(tester, _name, what, {
      if (what == 'seen') 'lane': lane ?? lanes.last,
      'width': size.width.round(),
      'height': size.height.round(),
    });
    if (!early) await tester.pump();
  }

  /// Someone unplugs the camera.
  Future<void> unplug(WidgetTester tester) async {
    await _call(tester, _name, 'broken');
    await tester.pump();
  }

  Future<Object?> _handle(MethodCall call) async {
    switch (call.method) {
      case 'allow':
        await asking?.future;
        return allowed;
      case 'film':
        await opening?.future;
        if (!camera) return null;
        if (early) await show(_tester, 'filmed', const Size(480, 640));
        filming = call.arguments['front'] as bool ? 'front' : 'back';
        return 7;
      case 'stop':
        filming = null;
      case 'look':
        final lane = call.arguments as int;
        lanes.add(lane);
        if (early) await show(_tester, 'seen', const Size(480, 640));
        return 1000 + lane;
      case 'lookAway':
        lanes.remove(call.arguments);
    }
    return null;
  }
}
