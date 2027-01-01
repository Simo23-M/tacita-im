import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'calls.dart';
import 'video.dart';
import 'player.dart';
import 'recorder.dart';
import 'rust/api.dart';

/// A window among others and a real keyboard, instead of a phone. A page is most often
/// that too.
bool get isDesktop => kIsWeb || defaultTargetPlatform == TargetPlatform.linux;

/// Whether there is a camera that is easy to point at something.
bool get canScan => !kIsWeb && defaultTargetPlatform == TargetPlatform.android;

/// Receiving messages while the app is not on the screen.
class BackgroundStatus {
  const BackgroundStatus({
    required this.on,
    required this.allowed,
    required this.battery,
    this.asked = true,
    this.notice = false,
  });

  final bool on;

  /// Whether the system lets the app show notifications.
  final bool allowed;

  /// Whether the system lets the app work while the phone sleeps.
  final bool battery;

  /// Whether the person has already been asked if they want it. Always, where notifications
  /// arrive in any case.
  final bool asked;

  /// Whether the system shows a fixed notice that only its settings can hide.
  final bool notice;
}

/// What only the system can do. The other side is `Bridge.kt` on Android, `system.cc` on
/// Linux and `browser/page_system.dart` in a page.
class System {
  System() {
    _channel.setMethodCallHandler((call) async {
      switch (call.method) {
        case 'opened':
          _events.add(SystemEvent.opened);
        case 'refresh':
          _events.add(SystemEvent.refresh);
      }
    });
  }

  /// Missing where that side has not been written yet.
  static System? find() => switch (defaultTargetPlatform) {
    _ when kIsWeb => System(),
    TargetPlatform.android || TargetPlatform.linux => System(),
    _ => null,
  };

  static const _channel = MethodChannel('im.tacita.app/system');
  final _events = StreamController<SystemEvent>.broadcast();

  Stream<SystemEvent> get events => _events.stream;

  /// A page shows the chats of a device, which keeps these for itself.
  bool get canCall => !kIsWeb;
  bool get canRecord => !kIsWeb;
  bool get canNotify => !kIsWeb;

  /// Passing text to another app is something that phones do.
  bool get canShare => !isDesktop;

  Future<void> share(String text) => _channel.invokeMethod('share', text);

  /// Opens a page in the browser, and tells whether there is one.
  Future<bool> openLink(Uri link) async =>
      await _channel.invokeMethod<bool>('openLink', '$link') ?? false;

  /// The model of the device and its system, for whoever reports a problem.
  Future<String?> describe() => _channel.invokeMethod('describe');

  /// Only phones have one list of contacts that every app can ask for.
  bool get hasContacts => !isDesktop;

  /// The name of the contact that the person chooses, or null. Nothing else leaves the
  /// list of contacts.
  Future<String?> pickContact() => _channel.invokeMethod('pickContact');

  /// The content of a picture that the person chooses, or null. With [video] also of a
  /// video, which on a phone takes a while to be made smaller. Never copied to the disk,
  /// where it would stay without encryption.
  Future<Uint8List?> pick({bool video = false}) =>
      _files('pick', {'video': video});

  /// The name and the content of any file that the person chooses, or null.
  Future<({String name, Uint8List data})?> pickFile() async {
    try {
      final file = await _files<Map<Object?, Object?>>('pickFile');
      if (file == null) return null;
      return (name: file['name']! as String, data: file['data']! as Uint8List);
    } on Problem catch (problem) {
      throw problem == Problem.badPicture ? Problem.emptyFile : problem;
    }
  }

  /// One for the whole app, so that only one thing at a time is heard.
  final player = Player();
  final recorder = Recorder();
  final calls = CallDevice();
  final video = VideoDevice();

  /// Writes a file where the person chooses, and tells whether it did. It leaves the
  /// encrypted database, and other apps may read it.
  Future<bool> saveFile({
    required String name,
    required String type,
    required Uint8List data,
  }) async =>
      await _files<bool>('saveFile', {
        'name': name,
        'type': type,
        'data': data,
      }) ??
      false;

  /// Where the core can write a copy of the chats, or read one: a file of the app itself,
  /// which does not exist now. Encrypted, and there only while a screen needs it.
  Future<String> copyPath() async => (await _files<String>('copyPath'))!;

  /// Writes that copy where the person chooses, and tells whether it did.
  Future<bool> saveCopy(String name) async =>
      await _files<bool>('saveCopy', name) ?? false;

  /// Puts there the one that the person chooses, and tells whether they did.
  Future<bool> pickCopy() async => await _files<bool>('pickCopy') ?? false;

  Future<void> dropCopy() => _channel.invokeMethod('dropCopy');

  Future<T?> _files<T>(String method, [Object? arguments]) async {
    try {
      return await _channel.invokeMethod<T>(method, arguments);
    } on PlatformException catch (error) {
      throw switch (error.code) {
        'too-large' => Problem.fileTooLarge,
        'unreadable' => Problem.badPicture,
        'bad-video' => MediaProblem.badVideo,
        _ => Problem.storage,
      };
    }
  }

  /// The chat of the notification that was tapped, once for each tap.
  Future<String?> takeOpened() => _channel.invokeMethod('takeOpened');

  Future<BackgroundStatus> status() => _status('status');

  /// Asks for permission first. Stays off if it is refused.
  Future<BackgroundStatus> turnOn() => _status('turnOn');

  Future<BackgroundStatus> turnOff() => _status('turnOff');

  /// Remembers that the person has been asked if they want it.
  Future<BackgroundStatus> asked() => _status('asked');

  /// Keeps what is on the screen out of screenshots and recordings, where the system can.
  Future<void> hideFromCapture(bool on) =>
      _channel.invokeMethod('hideFromCapture', on);

  /// Whether the system can recognise the person, for example by a fingerprint.
  Future<bool> canRecognise() async =>
      !isDesktop &&
      (await _channel.invokeMethod<bool>('canRecognise') ?? false);

  /// Asks the system to do it, and tells whether it was them.
  Future<bool> recognise(String reason) async =>
      await _channel.invokeMethod<bool>('recognise', reason) ?? false;

  Future<void> allowBattery() => _channel.invokeMethod('allowBattery');

  Future<void> openSettings() => _channel.invokeMethod('notificationSettings');

  /// Where the person can hide the fixed notice.
  Future<void> openNoticeSettings() => _channel.invokeMethod('noticeSettings');

  /// Shows or updates the notification of a chat, with how many [news] there are. Rings only
  /// if [alert] is set.
  Future<void> notify({
    required String chat,
    required String name,
    required int count,
    required bool alert,
    News news = News.messages,
  }) => _channel.invokeMethod('notify', {
    'chat': chat,
    'name': name,
    'count': count,
    'alert': alert,
    'news': news.name,
    // Android has its own texts, because it also uses them without Dart.
    if (isDesktop) ..._texts(name, count, news),
  });

  /// The same for the requests of strangers, all together.
  Future<void> notifyRequests(int count, {required bool alert}) => notify(
    chat: requestsNotification,
    name: systemStrings.requests,
    count: count,
    alert: alert,
  );

  Map<String, String> _texts(String name, int count, News news) => {
    'title': name.isEmpty ? systemStrings.appName : name,
    'body': switch (news) {
      News.messages => systemStrings.newMessages(count),
      News.missedCall => systemStrings.pastCallMissed,
      News.edits => systemStrings.messagesEdited(count),
    },
  };

  Future<void> cancel(String chat) => _channel.invokeMethod('cancel', chat);

  Future<BackgroundStatus> _status(String method) async {
    final status = (await _channel.invokeMapMethod<String, bool>(method))!;
    return BackgroundStatus(
      on: status['on']!,
      allowed: status['allowed']!,
      battery: status['battery']!,
      asked: status['asked'] ?? true,
      notice: status['notice'] ?? false,
    );
  }
}

/// What a notification of a chat is about. Android knows them by these names.
enum News {
  messages,

  /// The latest of what is unread is a call.
  missedCall,

  /// Messages that had already been read.
  edits,
}

/// Stands for the requests where notifications expect the id of a chat.
const requestsNotification = 'requests';

enum SystemEvent {
  /// A notification was tapped: see [System.takeOpened].
  opened,

  /// The phone woke for a moment to look for messages.
  refresh,
}
