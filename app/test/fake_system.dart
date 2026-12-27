import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:tacita/src/system.dart';

/// Answers as `Bridge.kt` and `system.cc` do.
class FakeSystem {
  static const _name = 'im.tacita.app/system';

  bool on = false;
  bool allowed = true;
  bool battery = true;
  String? opened;

  /// The contact that will be chosen.
  String? contact;

  /// The picture that will be chosen, or the problem met.
  Uint8List? picture;
  String? failure;

  /// Whether the person chooses where to put a file, or changes their mind.
  bool saves = true;
  final saved = <String, Uint8List>{};

  /// Unread messages in the notification of each chat.
  final shown = <String, int>{};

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
    return System();
  }

  /// Calls Dart from the system's side.
  Future<void> call(WidgetTester tester, String method) async {
    final message = const StandardMethodCodec().encodeMethodCall(
      MethodCall(method),
    );
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      _name,
      message,
      (_) {},
    );
    await tester.pumpAndSettle();
  }

  Future<Object?> _handle(MethodCall call) async {
    switch (call.method) {
      case 'pickContact':
        return contact;
      case 'pickPicture':
        if (failure case final code?) throw PlatformException(code: code);
        return picture;
      case 'saveFile':
        if (saves) {
          saved[call.arguments['name'] as String] =
              call.arguments['data'] as Uint8List;
        }
        return saves;
      case 'takeOpened':
        final chat = opened;
        opened = null;
        return chat;
      case 'turnOn':
        on = allowed;
      case 'turnOff':
        on = false;
      case 'allowBattery':
        batteryRequests++;
        return null;
      case 'notify':
        shown[call.arguments['chat'] as String] =
            call.arguments['unread'] as int;
        if (call.arguments case {
          'title': final String title,
          'body': final String body,
        }) {
          text = (title, body);
        }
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
    return {'on': on, 'allowed': allowed, 'battery': battery};
  }
}
