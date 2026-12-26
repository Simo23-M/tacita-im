import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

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

/// What only the phone's system can do. Android's side is `Bridge.kt`.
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
  static System? find() =>
      defaultTargetPlatform == TargetPlatform.android ? System() : null;

  static const _channel = MethodChannel('im.tacita.app/system');
  final _events = StreamController<SystemEvent>.broadcast();

  Stream<SystemEvent> get events => _events.stream;

  Future<void> share(String text) => _channel.invokeMethod('share', text);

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
  });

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

enum SystemEvent {
  /// A notification was tapped: see [System.takeOpened].
  opened,

  /// The phone woke for a moment to look for messages.
  refresh,
}
