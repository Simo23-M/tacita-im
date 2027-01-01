// Writing to someone before they have accepted, and being written to by strangers.

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/qr_view.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_system.dart';

void main() {
  Future<FakeTacita> start(
    WidgetTester tester, {
    void Function(FakeTacita)? prepare,
    FakeSystem? system,
    Size size = const Size(360, 780),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita();
    prepare?.call(tacita);
    final attached = (system ?? FakeSystem()).attach(tester);
    await tester.pumpWidget(
      TacitaApp(open: () async => tacita.opened, system: attached),
    );
    await tester.pumpAndSettle();
    return tacita;
  }

  /// Enough for a whole form, because lists only build what is on the screen.
  const tall = Size(360, 1600);

  Future<void> tap(WidgetTester tester, Finder finder) async {
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.tap(finder);
    await tester.pumpAndSettle();
  }

  Future<void> write(WidgetTester tester, String text) async {
    await tester.enterText(find.byType(TextField), text);
    await tester.pump();
    await tap(tester, find.byTooltip('Send'));
  }

  /// What the app has shared or copied.
  List<String> listen(WidgetTester tester) {
    final texts = <String>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') {
          texts.add(call.arguments['text'] as String);
        }
        return null;
      },
    );
    return texts;
  }

  setUp(() {
    final binding = TestWidgetsFlutterBinding.ensureInitialized();
    binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
  });

  group('first messages', () {
    testWidgets('are written beside the invite', (tester) async {
      final system = FakeSystem();
      final tacita = await start(
        tester,
        prepare: (it) => it.add('Bob', ChatState.invited),
        system: system,
      );
      await tap(tester, find.text('Bob'));
      expect(find.byType(QrView), findsOneWidget);
      // Only text: files need someone to be encrypted for.
      expect(find.byTooltip('Attach'), findsNothing);
      expect(find.byTooltip('Record a voice message'), findsNothing);
      final field = tester.widget<TextField>(find.byType(TextField));
      field.contentInsertionConfiguration!.onContentInserted(
        KeyboardInsertedContent(
          mimeType: 'image/png',
          uri: '',
          data: Uint8List.fromList([1]),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byType(TextField), findsOneWidget, reason: 'still here');
      await write(tester, 'hello');
      expect(tacita.sent, ['hello']);
      expect(find.text('hello'), findsOneWidget);
      expect(find.byType(QrView), findsOneWidget, reason: 'still to be used');

      // The text that is shared explains itself, and has the invite in it.
      await tap(tester, find.text('Share'));
      expect(system.shared.single, contains(goodInvite));
      expect(system.shared.single, contains('I wrote to you on Tacita'));

      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(find.text('You: hello'), findsOneWidget);
    });

    testWidgets('what is being written survives their arrival', (tester) async {
      final tacita = await start(
        tester,
        prepare: (it) => it.add('Bob', ChatState.invited),
      );
      await tap(tester, find.text('Bob'));
      await tester.enterText(find.byType(TextField), 'half a sent');
      tacita.setState('Bob', ChatState.ready);
      tacita.update(AppUpdate.chats);
      await tester.pumpAndSettle();
      expect(find.byType(QrView), findsNothing);
      expect(find.text('half a sent'), findsOneWidget);
      expect(find.byTooltip('Attach'), findsOneWidget);
    });

    testWidgets('the next message can begin while one is leaving', (
      tester,
    ) async {
      final tacita = await start(
        tester,
        prepare: (it) => it.add('Bob', ChatState.ready),
      );
      await tap(tester, find.text('Bob'));
      final field = tester.widget<TextField>(find.byType(TextField));
      for (final (after, rest) in [
        ('first, and more', ', and more'),
        ('first\nsecond', 'second'),
        ('another', 'another'),
        ('first', ''),
      ]) {
        tacita.sending = Completer();
        await tester.enterText(find.byType(TextField), 'first');
        await tester.pump();
        await tester.tap(find.byTooltip('Send'));
        await tester.pump();
        await tester.enterText(find.byType(TextField), after);
        tacita.sending!.complete();
        await tester.pumpAndSettle();
        expect(tacita.sent.last, 'first');
        expect(field.controller!.text, rest);
      }
    });
  });

  group('someone with a public id', () {
    Future<FakeTacita> open(WidgetTester tester) async {
      final tacita = await start(tester, size: tall);
      await tap(tester, find.text('I have an invite or an ID'));
      await tester.enterText(find.byType(TextField).last, goodId);
      await tap(tester, find.text('Next'));
      return tacita;
    }

    testWidgets('is written to at once', (tester) async {
      final tacita = await open(tester);
      expect(find.text('relay.example'), findsOneWidget);
      expect(tacita.chatList, isEmpty);
      FilledButton send() => tester.widget(find.byType(FilledButton).last);
      expect(send().onPressed, isNull, reason: 'there is nothing to read');
      await tester.enterText(find.byType(TextField).last, '  ');
      await tester.pump();
      expect(send().onPressed, isNull);
      await tester.enterText(find.byType(TextField).at(2), 'Shop');
      await tester.enterText(find.byType(TextField).last, 'Are you open?');
      await tester.pump();
      await tap(tester, find.widgetWithText(FilledButton, 'Send'));

      expect(tacita.chatList.single.name, 'Shop');
      expect(find.text('Are you open?'), findsOneWidget);
      expect(find.text('Waiting for them to accept'), findsOneWidget);
      await write(tester, 'Today?');
      expect(tacita.sent, ['Today?']);
      await tap(tester, find.byTooltip('Details'));
      await tap(tester, find.text('Delete request'));
      expect(find.textContaining('may have read it already'), findsOneWidget);
    });

    testWidgets('cannot be asked twice', (tester) async {
      final tacita = await open(tester);
      await tester.enterText(find.byType(TextField).last, 'Hello?');
      await tester.pump();
      tacita.failure = Problem.alreadyTalking;
      await tap(tester, find.widgetWithText(FilledButton, 'Send'));
      expect(find.textContaining('already have a chat'), findsOneWidget);
      expect(find.text('Hello?'), findsOneWidget);
    });
  });

  group('requests', () {
    Future<FakeTacita> open(WidgetTester tester) async {
      final tacita = await start(
        tester,
        prepare: (it) {
          it.addRequest(1, 'Carla', 'We met at the fair');
          it.addRequest(2, '', 'BUY NOW');
        },
      );
      expect(find.text('2 new requests'), findsOneWidget);
      expect(find.text('BUY NOW'), findsNothing, reason: 'strangers wait');
      await tap(tester, find.text('Requests'));
      return tacita;
    }

    testWidgets('are read before anything is answered', (tester) async {
      final tacita = await open(tester);
      expect(find.text('We met at the fair'), findsOneWidget);
      expect(find.text('BUY NOW'), findsOneWidget);
      expect(tacita.answers, isEmpty);
      expect(tacita.requestList.every((it) => it.seen), isTrue);
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(find.text('2 new requests'), findsNothing);
      expect(find.text('Requests'), findsOneWidget);
    });

    testWidgets('an accepted one becomes a chat', (tester) async {
      final tacita = await open(tester);
      await tap(tester, find.text('Accept').last);
      expect(find.text('Accept Carla?'), findsOneWidget);
      await tester.enterText(find.byType(TextField), 'Alice');
      await tap(tester, find.widgetWithText(TextButton, 'Accept'));
      expect(tacita.answers, ['accept 1 as Alice']);
      expect(find.text('We met at the fair'), findsOneWidget);
      expect(find.byType(TextField), findsOneWidget);
    });

    testWidgets('an unwanted one is deleted or blocked', (tester) async {
      final tacita = await open(tester);
      await tap(tester, find.text('Block').first);
      await tap(tester, find.text('Cancel'));
      expect(tacita.answers, isEmpty);
      await tap(tester, find.text('Block').first);
      await tap(tester, find.text('Block').last);
      expect(tacita.answers, ['block 2']);
      await tap(tester, find.text('Delete'));
      expect(tacita.answers, ['block 2', 'delete 1']);
      expect(find.text('No requests.'), findsOneWidget);
    });

    testWidgets('open beside the list, with the public id', (tester) async {
      final tacita = await start(
        tester,
        prepare: (it) {
          it.add('Bob', ChatState.ready);
          it.addRequest(1, 'Carla', 'We met at the fair');
        },
        size: const Size(1000, 700),
      );
      await tap(tester, find.text('Requests'));
      expect(find.text('We met at the fair'), findsOneWidget);
      expect(tacita.requestList.single.seen, isTrue);
      expect(find.text('1 new request'), findsNothing);
      await tap(tester, find.byIcon(Icons.more_vert));
      await tap(tester, find.text('Share my contact'));
      expect(find.text('Create ID'), findsOneWidget);
    });

    testWidgets('one that is gone is explained', (tester) async {
      final tacita = await open(tester);
      tacita.failure = Problem.storage;
      await tap(tester, find.text('Delete').first);
      expect(find.byType(SnackBar), findsOneWidget);
    });

    testWidgets('notify all together, without what they say', (tester) async {
      final system = FakeSystem()..on = true;
      final tacita = await start(tester, system: system);
      // Whoever is looking at the list needs no alert.
      tacita.addRequest(3, 'Dan', 'hi');
      tacita.update(AppUpdate.chats);
      await tester.pumpAndSettle();
      expect(system.shown, isEmpty);
      final states = [
        AppLifecycleState.inactive,
        AppLifecycleState.hidden,
        AppLifecycleState.paused,
      ];
      states.forEach(tester.binding.handleAppLifecycleStateChanged);
      await tester.pumpAndSettle();
      for (final id in [1, 2]) {
        tacita.addRequest(id, 'Carla', 'BUY NOW');
        tacita.update(AppUpdate.chats);
        await tester.pumpAndSettle();
      }
      expect(system.shown, {'requests': 3});
      expect(system.names, {'requests': 'Requests'});
      expect(system.alerts, 2);
      tacita.update(AppUpdate.chats);
      await tester.pumpAndSettle();
      expect(system.alerts, 2);

      for (final state in [
        ...states.reversed.skip(1),
        AppLifecycleState.resumed,
      ]) {
        tester.binding.handleAppLifecycleStateChanged(state);
      }
      system.opened = 'requests';
      await system.call(tester, 'opened');
      expect(find.text('BUY NOW'), findsNWidgets(2));
      expect(system.shown, isEmpty);
    });
  });

  group('the public id', () {
    Future<FakeTacita> open(WidgetTester tester, {FakeSystem? system}) async {
      final tacita = await start(tester, system: system, size: tall);
      await tap(tester, find.byIcon(Icons.more_vert));
      await tap(tester, find.text('Share my contact'));
      return tacita;
    }

    testWidgets('is off until its risks have been shown', (tester) async {
      final system = FakeSystem();
      final copied = listen(tester);
      final tacita = await open(tester, system: system);
      expect(find.byType(QrView), findsNothing);
      expect(find.textContaining('Strangers can write'), findsOneWidget);
      await tap(tester, find.text('Create ID'));
      expect(tacita.ownId, 'TACITA:FIRST');
      expect(find.byType(QrView), findsOneWidget);
      await tap(tester, find.text('Share'));
      expect(system.shared.single, contains('TACITA:FIRST'));
      expect(system.shared.single, contains('Write to me on Tacita'));
      await tap(tester, find.text('Copy'));
      expect(copied, ['TACITA:FIRST']);
      expect(find.text('Copied'), findsOneWidget);
      await tap(tester, find.text('Change ID'));
      await tap(tester, find.widgetWithText(TextButton, 'Change ID'));
      expect(find.text('Copied'), findsNothing, reason: 'this is another');
    });

    testWidgets('is changed and removed only after asking', (tester) async {
      final tacita = await open(tester);
      await tap(tester, find.text('Create ID'));
      await tap(tester, find.text('Change ID'));
      await tap(tester, find.text('Cancel'));
      expect(tacita.ownId, 'TACITA:FIRST');
      await tap(tester, find.text('Change ID'));
      await tap(tester, find.widgetWithText(TextButton, 'Change ID'));
      expect(tacita.ownId, 'TACITA:SECOND');
      await tap(tester, find.text('Remove ID'));
      await tap(tester, find.widgetWithText(TextButton, 'Remove ID'));
      expect(tacita.ownId, isNull);
      expect(find.text('Create ID'), findsOneWidget);
    });

    testWidgets('a wrong relay is explained', (tester) async {
      final tacita = await open(tester);
      await tap(tester, find.text('Another relay'));
      await tester.enterText(find.byType(TextField), 'relay.example');
      await tap(tester, find.text('Create ID'));
      expect(find.textContaining('not a relay address'), findsOneWidget);
      expect(tacita.ownId, isNull);
    });
  });

  testWidgets('large text fits on a small screen in both languages', (
    tester,
  ) async {
    tester.platformDispatcher.textScaleFactorTestValue = 1.6;
    addTearDown(tester.platformDispatcher.clearAllTestValues);
    const small = Size(320, 568);
    for (final locale in const [Locale('en'), Locale('it')]) {
      tester.platformDispatcher.localesTestValue = [locale];
      await tester.pumpWidget(const SizedBox());
      await start(
        tester,
        prepare: (it) {
          it.add('A name that is rather long', ChatState.asked);
          it.addRequest(1, 'Another ${'long ' * 12}name', 'word ' * 90);
          it.ownId = 'TACITA:${'X' * 160}';
        },
        size: small,
      );
      await tap(tester, find.byIcon(Icons.person_add_alt));
      await tap(tester, find.byType(FilledButton));
      await tap(tester, find.byType(TextButton).last);
      await tester.tap(find.byType(BackButton));
      await tester.pumpAndSettle();
      await tap(tester, find.text('A name that is rather long'));
      await tester.tap(find.byType(BackButton));
      await tester.pumpAndSettle();
      await tap(tester, find.byIcon(Icons.more_vert));
      await tap(tester, find.byType(MenuItemButton).first);
      await tester.drag(find.byType(ListView).last, const Offset(0, -700));
      await tester.pumpAndSettle();
    }
    // An overflow fails the test by itself.
  });
}
