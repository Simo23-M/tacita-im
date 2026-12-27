import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import 'player.dart';
import 'recorder.dart';
import 'rust/api.dart';

/// A window among others and a real keyboard, instead of a phone.
bool get isDesktop => defaultTargetPlatform == TargetPlatform.linux;

/// Receiving messages while the app is not on the screen.
class BackgroundStatus {
  const BackgroundStatus({
    required this.on,
    required this.allowed,
    required this.battery,
  });

  final bool on;

  /// Whether the system lets the app show notifications.
  final bool allowed;

  /// Whether the system lets the app work while the phone sleeps.
  final bool battery;
}

/// What only the system can do. The other side is `Bridge.kt` on Android and
/// `system.cc` on Linux.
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
    TargetPlatform.android || TargetPlatform.linux => System(),
    _ => null,
  };

  static const _channel = MethodChannel('im.tacita.app/system');
  final _events = StreamController<SystemEvent>.broadcast();

  Stream<SystemEvent> get events => _events.stream;

  /// Passing text to another app is something that phones do.
  bool get canShare => !isDesktop;

  Future<void> share(String text) => _channel.invokeMethod('share', text);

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

  /// One for the whole app, so that only one thing at a time is heard.
  final player = Player();
  final recorder = Recorder();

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

  Future<void> allowBattery() => _channel.invokeMethod('allowBattery');

  Future<void> openSettings() => _channel.invokeMethod('notificationSettings');

  /// Shows or updates the notification of a chat. Rings only if [alert] is set.
  Future<void> notify({
    required String chat,
    required String name,
    required int unread,
    required bool alert,
  }) => _channel.invokeMethod('notify', {
    'chat': chat,
    'name': name,
    'unread': unread,
    'alert': alert,
    // Android has its own texts, because it also uses them without Dart.
    if (isDesktop) ..._texts(name, unread),
  });

  /// The same for the requests of strangers, all together.
  Future<void> notifyRequests(int count, {required bool alert}) => notify(
    chat: requestsNotification,
    name: _strings.requests,
    unread: count,
    alert: alert,
  );

  Map<String, String> _texts(String name, int unread) => {
    'title': name.isEmpty ? _strings.appName : name,
    'body': _strings.newMessages(unread),
  };

  /// For what is shown outside of the app.
  Strings get _strings => lookupStrings(
    basicLocaleListResolution(
      PlatformDispatcher.instance.locales,
      Strings.supportedLocales,
    ),
  );

  Future<void> cancel(String chat) => _channel.invokeMethod('cancel', chat);

  Future<BackgroundStatus> _status(String method) async {
    final status = (await _channel.invokeMapMethod<String, bool>(method))!;
    return BackgroundStatus(
      on: status['on']!,
      allowed: status['allowed']!,
      battery: status['battery']!,
    );
  }
}

/// Stands for the requests where notifications expect the id of a chat.
const requestsNotification = 'requests';

enum SystemEvent {
  /// A notification was tapped: see [System.takeOpened].
  opened,

  /// The phone woke for a moment to look for messages.
  refresh,
}
