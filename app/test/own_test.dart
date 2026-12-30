import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/avatar.dart';
import 'package:tacita/src/qr_view.dart';
import 'package:tacita/src/quote.dart';
import 'package:tacita/src/rust/api.dart';
import 'package:tacita/src/screens/once.dart';

import 'fake.dart';
import 'fake_system.dart';

/// What people choose for themselves: profile, relays and notifications. Then answers,
/// photos to open once and how far a message has gone.
void main() {
  late FakeSystem system;
  setUp(() {
    system = FakeSystem();
    TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed);
  });

  /// Not until it settles: something may be turning without end.
  Future<void> settle(WidgetTester tester) async {
    for (var frame = 0; frame < 5; frame++) {
      await tester.pump(const Duration(milliseconds: 300));
    }
  }

  Future<FakeTacita> start(
    WidgetTester tester, {
    void Function(FakeTacita)? prepare,
    Size size = const Size(360, 780),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita();
    prepare?.call(tacita);
    await tester.pumpWidget(
      TacitaApp(open: () async => tacita.opened, system: system.attach(tester)),
    );
    await settle(tester);
    return tacita;
  }

  Future<void> tap(WidgetTester tester, Finder finder) async {
    await tester.ensureVisible(finder);
    await tester.pump();
    await tester.tap(finder);
    await settle(tester);
  }

  Future<void> open(WidgetTester tester) async {
    await tester.tap(find.text('Open the photo'));
    await tester.pump();
    // A real picture is drawn outside of the time of these tests.
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 50)),
    );
    await settle(tester);
  }

  Future<FakeTacita> talk(
    WidgetTester tester,
    List<ChatMessage> messages,
  ) async {
    final tacita = await start(
      tester,
      prepare: (it) => it.add('Bob', ChatState.ready, messages),
    );
    await tap(tester, find.text('Bob'));
    return tacita;
  }

  group('receiving with the app closed', () {
    setUp(() => system.asked = false);
    final question = find.text('Receive messages when Tacita is closed?');

    testWidgets('is proposed once, when someone could write', (tester) async {
      final tacita = await start(tester);
      expect(question, findsNothing);
      tacita.add('Bob', ChatState.invited);
      tacita.update(AppUpdate.chats);
      await settle(tester);
      expect(question, findsOneWidget);
      expect(system.on, isFalse);
      await tap(tester, find.text('Turn on'));
      expect((system.on, system.asked), (true, true));
      expect(find.byTooltip('Notifications'), findsNothing);
      tacita.update(AppUpdate.chats);
      await settle(tester);
      expect(question, findsNothing);
    });

    testWidgets('a no is remembered, and stays visible', (tester) async {
      final tacita = await start(
        tester,
        prepare: (it) => it.add('Bob', ChatState.ready),
      );
      await tap(tester, find.text('Not now'));
      expect((system.on, system.asked), (false, true));
      tacita.update(AppUpdate.chats);
      await settle(tester);
      expect(question, findsNothing);
      expect(find.byTooltip('Notifications'), findsOneWidget);
    });

    testWidgets('what the phone limits is on the list too', (tester) async {
      system
        ..on = true
        ..battery = false;
      await start(tester, prepare: (it) => it.add('Bob', ChatState.ready));
      await tap(tester, find.byTooltip('Notifications'));
      expect(find.textContaining('may delay messages'), findsOneWidget);
    });
  });

  group('the profile', () {
    testWidgets('has a name and a picture', (tester) async {
      system.picture = Uint8List.fromList([1, 2]);
      final tacita = await start(tester, size: const Size(360, 1200));
      await tap(tester, find.byTooltip('Profile'));
      await tap(tester, find.text('Add a picture'));
      expect(tacita.profilePicture, isNotEmpty);
      expect(find.textContaining('write one'), findsOneWidget);
      await tester.enterText(find.byType(TextField), 'Ann');
      await tester.pump();
      await tap(tester, find.byTooltip('Save'));
      expect(tacita.profileName, 'Ann');
      await tap(tester, find.text('Remove'));
      expect(tacita.profilePicture, isEmpty);
      expect(find.text('Add a picture'), findsOneWidget);
    });

    testWidgets('a picture that cannot be read changes nothing', (
      tester,
    ) async {
      system.failure = 'unreadable';
      final tacita = await start(tester);
      await tap(tester, find.byTooltip('Profile'));
      await tap(tester, find.text('Add a picture'));
      expect(find.byType(SnackBar), findsOneWidget);
      expect(tacita.profilePicture, isEmpty);
    });

    testWidgets('receipts can be turned off', (tester) async {
      final tacita = await start(tester);
      await tap(tester, find.byTooltip('Profile'));
      await tap(tester, find.text('Confirm what arrives'));
      expect(tacita.receipts, isFalse);
      expect(tester.widget<Switch>(find.byType(Switch)).value, isFalse);
    });

    testWidgets('is shared with a code', (tester) async {
      final tacita = await start(tester);
      await tap(tester, find.byTooltip('Profile'));
      await tap(tester, find.text('Share my contact'));
      expect(find.byType(QrView), findsNothing, reason: 'risks come first');
      await tap(tester, find.text('Create ID'));
      expect(find.byType(QrView), findsOneWidget);
      expect(tacita.changes, isEmpty);
    });

    testWidgets('faces are in the list, or how a name begins', (tester) async {
      await start(
        tester,
        prepare: (it) {
          it
            ..add('Bob', ChatState.ready)
            ..add('marta', ChatState.ready)
            ..faces.add('Bob');
        },
      );
      expect(find.byType(Avatar), findsNWidgets(2));
      expect(find.text('M'), findsOneWidget);
      expect(find.byType(RawImage), findsOneWidget);
    });
  });

  group('relays', () {
    Future<FakeTacita> open(WidgetTester tester) async {
      final tacita = await start(tester);
      await tap(tester, find.byTooltip('More'));
      await tap(tester, find.text('Relays'));
      return tacita;
    }

    testWidgets('are added, chosen and removed', (tester) async {
      final tacita = await open(tester);
      final add = find.widgetWithText(FilledButton, 'Add');
      expect(tester.widget<FilledButton>(add).onPressed, isNull);
      await tester.enterText(find.byType(TextField), 'nonsense');
      await tester.pump();
      await tap(tester, add);
      expect(find.textContaining('not a relay address'), findsOneWidget);
      expect(find.text('nonsense'), findsOneWidget);
      await tester.enterText(find.byType(TextField), 'KEY@home.example');
      await tester.pump();
      await tap(tester, add);
      expect(tacita.relayList, [goodRelay, 'KEY@home.example']);
      expect(find.text('nonsense'), findsNothing);

      await tap(tester, find.text('home.example'));
      expect(tacita.relayList, ['KEY@home.example', goodRelay]);
      await tap(tester, find.byTooltip('Remove home.example'));
      expect(find.textContaining('keep working'), findsOneWidget);
      await tap(tester, find.text('Remove'));
      expect(tacita.relayList, [goodRelay]);
    });

    testWidgets('the chosen one is proposed for a new chat', (tester) async {
      await start(
        tester,
        prepare: (it) => it.relayList.insert(0, 'KEY@home.example'),
      );
      await tap(tester, find.text('Create an invite'));
      await tap(tester, find.text('Create'));
      expect(find.textContaining('not a relay address'), findsOneWidget);
      await tap(tester, find.text(goodRelay.split('@').last));
      await tap(tester, find.text('Create'));
      expect(find.byType(QrView), findsOneWidget);
    });

    testWidgets('without any the address is written', (tester) async {
      final tacita = await start(tester, prepare: (it) => it.relayList.clear());
      await tap(tester, find.text('Create an invite'));
      expect(find.text('Another relay'), findsNothing);
      await tester.enterText(find.byType(TextField).last, goodRelay);
      await tap(tester, find.text('Create'));
      expect(tacita.chatList, hasLength(1));
    });
  });

  testWidgets('a chat is deleted from the list', (tester) async {
    final tacita = await start(
      tester,
      prepare: (it) => it
        ..add('Bob', ChatState.ready)
        ..addGroup('Trip', groupOf()),
    );
    await tester.longPress(find.text('Trip'));
    await settle(tester);
    expect(find.text('Leave group'), findsOneWidget);
    await tester.tapAt(Offset.zero);
    await settle(tester);
    await tester.tap(find.text('Bob'), buttons: kSecondaryButton);
    await settle(tester);
    await tap(tester, find.text('Delete chat'));
    expect(tacita.chatList, hasLength(2), reason: 'it asks first');
    await tap(tester, find.text('Delete'));
    expect(tacita.chatList.single.name, 'Trip');
  });

  group('an answer', () {
    testWidgets('quotes a message, until one changes their mind', (
      tester,
    ) async {
      final tacita = await talk(tester, [
        'Lunch?'.from(outgoing: false, number: 4),
      ]);
      Future<void> drag(double distance) async {
        await tester.drag(find.text('Lunch?'), Offset(distance, 0));
        await settle(tester);
      }

      await drag(50);
      expect(find.byType(QuoteView), findsNothing, reason: 'not enough');
      await drag(90);
      expect(find.byType(QuoteView), findsOneWidget);
      await tap(tester, find.byTooltip('Do not reply'));
      expect(find.byType(QuoteView), findsNothing);
      await drag(90);
      await tester.enterText(find.byType(TextField), 'Yes');
      await tester.pump();
      await tap(tester, find.byTooltip('Send'));
      expect(tacita.sent, ['Yes']);
      expect(tacita.answered, [4]);
      expect(find.byType(QuoteView), findsNothing);
      await tester.enterText(find.byType(TextField), 'At one');
      await tester.pump();
      await tap(tester, find.byTooltip('Send'));
      expect(tacita.answered, [4, null]);
    });

    testWidgets('can be chosen while a message is leaving', (tester) async {
      final tacita = await talk(tester, [
        'Lunch?'.from(outgoing: false, number: 4),
      ]);
      tacita.sending = Completer();
      await tester.enterText(find.byType(TextField), 'Hello');
      await tester.pump();
      await tester.tap(find.byTooltip('Send'));
      await tester.pump();
      await tester.drag(find.text('Lunch?'), const Offset(120, 0));
      await settle(tester);
      tacita.sending!.complete();
      await settle(tester);
      expect(tacita.answered, [null]);
      expect(find.byType(QuoteView), findsOneWidget);
      await tester.enterText(find.byType(TextField), 'Yes');
      await tester.pump();
      await tap(tester, find.byTooltip('Send'));
      expect(tacita.answered, [null, 4]);
    });

    testWidgets('can be a photo', (tester) async {
      system.picture = Uint8List.fromList([1, 2]);
      final tacita = await talk(tester, [
        fileMessage(FileKind.photo, message: 9),
      ]);
      await tester.drag(find.byType(Answerable), const Offset(120, 0));
      await settle(tester);
      expect(find.byType(QuoteView), findsOneWidget);
      await tap(tester, find.byTooltip('Attach'));
      await tap(tester, find.text('Photo, GIF or video'));
      await tap(tester, find.byTooltip('Send'));
      expect(tacita.answered, [9]);
      expect(find.byType(QuoteView), findsNothing);
    });

    testWidgets('shows who said what, also if it is gone', (tester) async {
      Quote quote({int? number, String text = '', bool once = false}) => Quote(
        number: number,
        outgoing: false,
        text: text,
        file: once ? FileKind.photo : null,
        once: once,
      );
      await talk(tester, [
        'A'.from(outgoing: true, quote: quote(number: 1, text: 'Hi\nthere')),
        'B'.from(outgoing: true, quote: quote()),
        'C'.from(outgoing: true, quote: quote(number: 2, once: true)),
      ]);
      expect(find.text('Hi there'), findsOneWidget);
      expect(find.text('Message no longer on this device'), findsOneWidget);
      expect(find.text('Photo to open once'), findsOneWidget);
    });

    testWidgets('is not possible to what has no number', (tester) async {
      await talk(tester, ['old'.from(outgoing: false)]);
      await tester.drag(find.text('old'), const Offset(120, 0));
      await settle(tester);
      expect(find.byType(QuoteView), findsNothing);
    });
  });

  testWidgets('it is seen how far a message has gone', (tester) async {
    await talk(tester, [
      'one'.from(outgoing: true, waiting: true, arrived: false),
      'two'.from(outgoing: true, arrived: false),
      'three'.from(outgoing: true, arrived: true),
      'four'.from(outgoing: true),
    ]);
    for (final label in [
      'Not sent yet',
      'Sent, not yet confirmed',
      'On their device',
    ]) {
      expect(
        find.bySemanticsLabel(RegExp('(^|\n)$label(\n|\$)')),
        findsOneWidget,
        reason: label,
      );
    }
  });

  testWidgets('what a newer version sends is said', (tester) async {
    await talk(tester, [
      const ChatMessage(
        number: 1,
        known: true,
        deleted: false,
        edited: false,
        forwarded: false,
        mentions: [],
        mentionsYou: false,
        lasting: 0,
        reactions: [],
        text: '',
        spent: false,
        later: true,
        outgoing: false,
        waiting: false,
        time: 1767000000,
      ),
    ]);
    expect(find.textContaining('newer version'), findsOneWidget);
  });

  group('a photo to open once', () {
    testWidgets('is sent without a caption', (tester) async {
      system.picture = Uint8List.fromList([1, 2]);
      final tacita = await talk(tester, []);
      await tap(tester, find.byTooltip('Attach'));
      await tap(tester, find.text('Photo, GIF or video'));
      await tester.enterText(find.byType(TextField), 'secret');
      await tap(tester, find.text('Can always be opened'));
      await tap(tester, find.text('Once: 10 s'));
      expect(find.byType(TextField), findsNothing);
      expect(find.textContaining('another camera'), findsOneWidget);
      await tap(tester, find.byTooltip('Send'));
      expect(tacita.sentOnce, [10]);
      expect(tacita.sentFiles.single.$2, '');
      expect(find.byType(OnceView), findsOneWidget);
    });

    testWidgets('closes by itself and is gone', (tester) async {
      final tacita = await talk(tester, [
        fileMessage(FileKind.photo, once: 10),
      ]);
      expect(find.byType(RawImage), findsNothing);
      await open(tester);
      expect(tacita.openedOnce, [7]);
      expect(system.hidden, isTrue);
      expect(find.byType(RawImage), findsOneWidget);
      for (var second = 0; second < 7; second++) {
        await tester.pump(const Duration(seconds: 1));
      }
      expect(find.byType(OnceScreen), findsOneWidget);
      await tester.pump(const Duration(seconds: 2));
      await settle(tester);
      expect(find.byType(OnceScreen), findsNothing);
      expect(system.hidden, isFalse);
      expect(find.text('Photo opened'), findsOneWidget);
      await tester.tap(find.text('Photo opened'));
      await settle(tester);
      expect(find.byType(OnceScreen), findsNothing);
    });

    testWidgets('without a time lasts until it is closed', (tester) async {
      await talk(tester, [fileMessage(FileKind.photo, once: 0)]);
      await open(tester);
      await tester.pump(const Duration(minutes: 1));
      expect(find.byType(RawImage), findsOneWidget);
      await tester.tap(find.byType(BackButton));
      await settle(tester);
      expect(find.text('Photo opened'), findsOneWidget);
    });

    testWidgets('closes when the app is left', (tester) async {
      await talk(tester, [fileMessage(FileKind.photo, once: 0)]);
      await open(tester);
      final states = [AppLifecycleState.inactive, AppLifecycleState.hidden];
      states.forEach(tester.binding.handleAppLifecycleStateChanged);
      for (final state in [
        AppLifecycleState.inactive,
        AppLifecycleState.resumed,
      ]) {
        tester.binding.handleAppLifecycleStateChanged(state);
      }
      await tester.pump();
      expect(find.byType(RawImage), findsNothing, reason: 'not for a moment');
      await settle(tester);
      expect(find.byType(OnceScreen), findsNothing);
    });

    testWidgets('that cannot be opened is explained', (tester) async {
      final tacita = await talk(tester, [fileMessage(FileKind.photo, once: 3)]);
      tacita.failure = Problem.storage;
      await open(tester);
      expect(find.byType(OnceScreen), findsOneWidget);
      expect(find.textContaining('could not save or read'), findsWidgets);
    });

    testWidgets('is not opened by who sends it', (tester) async {
      await talk(tester, [spentPhoto(outgoing: true)]);
      await tester.tap(find.text('Photo to open once'));
      await settle(tester);
      expect(find.byType(OnceScreen), findsNothing);
    });
  });

  testWidgets('large text fits on a small screen in both languages', (
    tester,
  ) async {
    tester.platformDispatcher.textScaleFactorTestValue = 1.6;
    addTearDown(tester.platformDispatcher.clearAllTestValues);
    system.picture = Uint8List.fromList([1, 2]);
    for (final locale in const [Locale('en'), Locale('it')]) {
      tester.platformDispatcher.localesTestValue = [locale];
      await tester.pumpWidget(const SizedBox());
      system.asked = false;
      await start(
        tester,
        prepare: (it) => it.add('A name that is rather long', ChatState.ready, [
          'x'.from(outgoing: false, number: 1),
          fileMessage(FileKind.photo, once: 10, message: 2),
        ]),
        size: const Size(320, 568),
      );
      await tap(tester, find.byType(TextButton).first);
      await tap(tester, find.byIcon(Icons.account_circle_outlined));
      await tester.drag(find.byType(ListView).last, const Offset(0, -900));
      await settle(tester);
      await tester.tap(find.byType(BackButton));
      await settle(tester);
      await tap(tester, find.text('A name that is rather long'));
      await tester.drag(find.text('x'), const Offset(120, 0));
      await settle(tester);
      expect(find.byType(QuoteView), findsOneWidget);
      await tap(tester, find.byIcon(Icons.add));
      await tap(tester, find.byType(MenuItemButton).first);
      await tap(tester, find.byIcon(Icons.timer_off_outlined));
      await tap(tester, find.byType(MenuItemButton).last);
      expect(find.byType(TextField), findsNothing);
    }
    // An overflow fails the test by itself.
  });
}
