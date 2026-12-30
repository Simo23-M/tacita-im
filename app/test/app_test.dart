import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:camera_platform_interface/camera_platform_interface.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/l10n/strings.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/layout.dart';
import 'package:tacita/src/problem.dart';
import 'package:tacita/src/qr_view.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_camera.dart';
import 'fake_system.dart';

void main() {
  Future<FakeTacita> start(
    WidgetTester tester, [
    void Function(FakeTacita)? prepare,
    Size size = const Size(360, 780), // An ordinary phone.
    FakeSystem? system,
  ]) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita();
    prepare?.call(tacita);
    final app = TacitaApp(
      open: () async => tacita.opened,
      system: (system ?? FakeSystem()).attach(tester),
    );
    await tester.pumpWidget(app);
    await tester.pumpAndSettle();
    return tacita;
  }

  Future<void> leave(WidgetTester tester) async {
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.paused,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    await tester.pumpAndSettle();
  }

  Future<void> comeBack(WidgetTester tester) async {
    for (final state in [
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    await tester.pumpAndSettle();
  }

  setUp(() {
    final binding = TestWidgetsFlutterBinding.ensureInitialized();
    binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
  });

  testWidgets('an invite is created and shown', (tester) async {
    final tacita = await start(tester);
    expect(find.text('No chats yet'), findsOneWidget);
    await tester.tap(find.text('Create an invite'));
    await tester.pumpAndSettle();
    expect(find.text('relay.example'), findsOneWidget, reason: 'the first');
    await tester.enterText(find.byType(TextField).at(1), 'Alice');
    await tester.tap(find.text('Create'));
    await tester.pumpAndSettle();
    expect(tacita.yourNames, {'new': 'Alice'});
    expect(find.byType(QrView), findsOneWidget);
    expect(find.text('Share'), findsOneWidget);

    // One's own name is never taken for that of the other person.
    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(find.text('Alice'), findsNothing);
    expect(find.text('Invite'), findsOneWidget);
    // They have accepted and introduced themselves.
    tacita.theirNames['new'] = 'Bob';
    tacita.update(AppUpdate.chats);
    await tester.pumpAndSettle();
    expect(find.text('Bob'), findsOneWidget);

    // The next time there is no need to write it again.
    await tester.tap(find.byTooltip('New chat'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('I have an invite or an ID'));
    await tester.pumpAndSettle();
    expect(find.text('Alice'), findsOneWidget);
  });

  testWidgets('a contact is invited by name', (tester) async {
    final system = FakeSystem();
    final tacita = await start(tester, null, const Size(360, 780), system);
    await tester.tap(find.text('Create an invite'));
    await tester.pumpAndSettle();
    // Changing one's mind loses nothing.
    await tester.enterText(find.byType(TextField).first, 'Mar');
    await tester.tap(find.byTooltip('Choose from contacts'));
    await tester.pumpAndSettle();
    expect(find.text('Mar'), findsOneWidget);

    system.contact = 'Marta';
    await tester.tap(find.byTooltip('Choose from contacts'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Create'));
    await tester.pumpAndSettle();
    expect(tacita.chatList.single.name, 'Marta');
    expect(tacita.yourNames, {'new': ''}, reason: 'it is not sent');
  });

  testWidgets('a wrong relay is explained and nothing typed is lost', (
    tester,
  ) async {
    await start(tester);
    await tester.tap(find.text('Create an invite'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Another relay'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField).last, 'relay.example');
    await tester.tap(find.text('Create'));
    await tester.pumpAndSettle();
    expect(find.textContaining('not a relay address'), findsOneWidget);
    expect(find.widgetWithText(TextField, 'relay.example'), findsOneWidget);
  });

  testWidgets('the relay is shown before an invite is accepted', (
    tester,
  ) async {
    final tacita = await start(tester);
    await tester.tap(find.text('I have an invite or an ID'));
    await tester.pumpAndSettle();
    final field = find.byType(TextField).last;
    await tester.enterText(field, goodInvite);
    await tester.tap(find.text('Next'));
    await tester.pumpAndSettle();
    expect(find.text('relay.example'), findsOneWidget);
    expect(find.textContaining('sees your IP address'), findsOneWidget);
    expect(tacita.chatList, isEmpty);

    // Changing the invite asks again.
    await tester.enterText(field, 'other');
    await tester.pumpAndSettle();
    expect(find.text('Accept'), findsNothing);
    await tester.enterText(field, goodInvite);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Next'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Accept'));
    await tester.pumpAndSettle();
    expect(find.text('You are connected'), findsOneWidget);
  });

  group('scanning', () {
    Future<FakeCamera> scan(WidgetTester tester, [FakeCamera? camera]) async {
      final fake = camera ?? FakeCamera();
      CameraPlatform.instance = fake;
      await start(tester);
      await tester.tap(find.text('I have an invite or an ID'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Scan a QR code'));
      await tester.pumpAndSettle();
      return fake;
    }

    testWidgets('an invite is read and its relay shown', (tester) async {
      final camera = await scan(tester);
      expect(camera.audio, isFalse);
      camera.show('');
      camera.show('https://example.com');
      await tester.pumpAndSettle();
      expect(find.textContaining('not from Tacita'), findsOneWidget);
      // More pictures than can be read at once.
      for (var i = 0; i < 5; i++) {
        camera.show(goodInvite);
      }
      await tester.pumpAndSettle();
      expect(find.text('relay.example'), findsOneWidget);
      expect(find.text('Accept'), findsOneWidget);
      expect(camera.open, 0);
      expect(camera.streaming, isFalse);
    }, skip: inBrowser);

    testWidgets('the camera is released in the background', (tester) async {
      final camera = await scan(tester);
      expect(camera.open, 1);
      final states = [
        AppLifecycleState.inactive,
        AppLifecycleState.hidden,
        AppLifecycleState.paused,
      ];
      states.forEach(tester.binding.handleAppLifecycleStateChanged);
      await tester.pumpAndSettle();
      expect(camera.open, 0);
      expect(camera.streaming, isFalse);
      for (final state in [
        ...states.reversed.skip(1),
        AppLifecycleState.resumed,
      ]) {
        tester.binding.handleAppLifecycleStateChanged(state);
      }
      await tester.pumpAndSettle();
      expect(camera.open, 1);
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(camera.open, 0);
      expect(camera.streaming, isFalse);
    });

    testWidgets('leaving while the camera starts releases it', (tester) async {
      final camera = FakeCamera()..starting = Completer();
      await scan(tester, camera);
      await tester.pageBack();
      await tester.pumpAndSettle();
      camera.starting!.complete();
      await tester.pumpAndSettle();
      expect(camera.open, 0);
      expect(camera.streaming, isFalse);
    });

    testWidgets('a refused permission is explained', (tester) async {
      await scan(tester, FakeCamera()..error = 'CameraAccessDenied');
      expect(find.textContaining('may not use the camera'), findsOneWidget);
    });

    testWidgets('a missing camera is explained', (tester) async {
      await scan(tester, FakeCamera()..cameras.clear());
      expect(find.textContaining('does not work right now'), findsOneWidget);
    });
  });

  group('notifications', () {
    void receive(FakeTacita tacita, String chat, String text) {
      tacita.messageLists[chat]!.insert(0, text.from(outgoing: false));
      tacita.unread.update(chat, (count) => count + 1, ifAbsent: () => 1);
      tacita.update(AppUpdate.chats);
    }

    void friends(FakeTacita tacita) {
      tacita.add('Bob', ChatState.ready);
      tacita.add('Marta', ChatState.ready);
    }

    testWidgets('appear in the background and go away when read', (
      tester,
    ) async {
      final system = FakeSystem()..on = true;
      final tacita = await start(tester, friends, const Size(360, 780), system);
      // While someone looks at the list a number is enough.
      receive(tacita, 'Bob', 'one');
      await tester.pumpAndSettle();
      expect(system.shown, isEmpty);
      expect(find.bySemanticsLabel(RegExp('1 unread message')), findsOneWidget);

      await leave(tester);
      expect(system.shown, isEmpty, reason: 'nothing new since then');
      receive(tacita, 'Bob', 'two');
      receive(tacita, 'Marta', 'three');
      await tester.pumpAndSettle();
      expect(system.shown, {'Bob': 2, 'Marta': 1});
      expect(system.alerts, 2);
      // Another change that brings no messages does not ring again.
      tacita.update(AppUpdate.chats);
      await tester.pumpAndSettle();
      expect(system.alerts, 2);

      await comeBack(tester);
      expect(system.shown.keys, ['Bob', 'Marta']);
      await tester.tap(find.text('Bob'));
      await tester.pumpAndSettle();
      expect(system.shown.keys, ['Marta']);
      expect(tacita.unread, {'Marta': 1});
    });

    testWidgets('tell that what was read has been edited', (tester) async {
      final system = FakeSystem()..on = true;
      final tacita = await start(tester, friends, const Size(360, 780), system);
      Future<void> edit(String chat, int count) async {
        tacita.revised[chat] = Revised(count: count, last: 1);
        tacita.update(AppUpdate.chats);
        await tester.pumpAndSettle();
      }

      await leave(tester);
      await edit('Bob', 1);
      expect(system.shown, {'Bob': 1});
      expect(system.edited, {'Bob'});
      expect(system.alerts, 1);
      // The same message again.
      await edit('Bob', 1);
      expect(system.alerts, 1);
      await edit('Bob', 2);
      expect((system.shown['Bob'], system.alerts), (2, 2));
      tacita.muted['Marta'] = 253402300799;
      await edit('Marta', 1);
      expect(system.shown.keys, ['Bob']);

      // New messages say more.
      receive(tacita, 'Bob', 'new');
      await tester.pumpAndSettle();
      expect(system.shown, {'Bob': 1});
      expect(system.edited, isEmpty);

      await comeBack(tester);
      await tester.tap(find.text('Bob'));
      await tester.pumpAndSettle();
      expect(system.shown, isEmpty);
      expect(tacita.revised.keys, ['Marta']);
      await leave(tester);
      await edit('Bob', 1);
      expect(system.edited, {'Bob'});
      tacita.revised.remove('Bob');
      tacita.update(AppUpdate.chats);
      await tester.pumpAndSettle();
      expect(system.shown, isEmpty, reason: 'seen on another device');
    });

    testWidgets('an open chat is read only while it is on the screen', (
      tester,
    ) async {
      final system = FakeSystem()..on = true;
      final tacita = await start(tester, friends, const Size(360, 780), system);
      await tester.tap(find.text('Bob'));
      await tester.pumpAndSettle();
      receive(tacita, 'Bob', 'one');
      await tester.pumpAndSettle();
      expect(tacita.unread, isEmpty);

      await tester.tap(find.byTooltip('Details'));
      await tester.pumpAndSettle();
      receive(tacita, 'Bob', 'two');
      await tester.pumpAndSettle();
      expect(tacita.unread, {'Bob': 1});
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(tacita.unread, isEmpty);

      await leave(tester);
      receive(tacita, 'Bob', 'three');
      await tester.pumpAndSettle();
      expect(system.shown, {'Bob': 1});
      await comeBack(tester);
      expect(system.shown, isEmpty);
      expect(tacita.unread, isEmpty);
    });

    testWidgets('without a window old messages are shown silently', (
      tester,
    ) async {
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.detached);
      final system = FakeSystem()..on = true;
      final tacita = await start(
        tester,
        (tacita) {
          friends(tacita);
          tacita.unread['Bob'] = 3;
        },
        const Size(360, 780),
        system,
      );
      expect(tacita.idle, isTrue);
      expect(system.shown, {'Bob': 3});
      expect(system.alerts, 0);
      receive(tacita, 'Bob', 'new');
      await tester.pumpAndSettle();
      expect(system.alerts, 1);
      final refreshes = tacita.refreshes;
      await system.call(tester, 'refresh');
      expect(tacita.refreshes, refreshes + 1);

      // The tap opens a window, straight to this state.
      system.opened = 'Bob';
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await system.call(tester, 'opened');
      expect(tacita.idle, isFalse);
      expect(tacita.unread, isEmpty);
      expect(system.shown, isEmpty);
    }, skip: inBrowser);

    testWidgets('do not appear if turned off', (tester) async {
      final system = FakeSystem();
      final tacita = await start(tester, friends, const Size(360, 780), system);
      await leave(tester);
      receive(tacita, 'Bob', 'one');
      await tester.pumpAndSettle();
      expect(system.shown, isEmpty);
    });

    testWidgets('tapping one opens its chat', (tester) async {
      final system = FakeSystem()..opened = 'Marta';
      await start(tester, friends, const Size(360, 780), system);
      expect(find.widgetWithText(AppBar, 'Marta'), findsOneWidget);
      system.opened = 'Bob';
      await system.call(tester, 'opened');
      expect(find.widgetWithText(AppBar, 'Bob'), findsOneWidget);
      system.opened = 'nobody';
      await system.call(tester, 'opened');
      expect(find.widgetWithText(AppBar, 'Bob'), findsOneWidget);
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(find.widgetWithText(AppBar, 'Tacita'), findsOneWidget);
    });

    testWidgets('are turned on, or it is explained why not', (tester) async {
      final system = FakeSystem()
        ..allowed = false
        ..battery = false;
      await start(tester, friends, const Size(360, 780), system);
      await tester.tap(find.byTooltip('Notifications'));
      await tester.pumpAndSettle();
      expect(find.textContaining('does not let'), findsNothing);
      await tester.tap(find.byType(Switch));
      await tester.pumpAndSettle();
      expect(system.on, isFalse);
      expect(find.textContaining('does not let'), findsOneWidget);

      system.allowed = true;
      await tester.tap(find.byType(Switch));
      await tester.pumpAndSettle();
      expect(system.on, isTrue);
      expect(system.batteryRequests, 1);
      expect(find.textContaining('does not let'), findsNothing);
      expect(find.textContaining('may delay messages'), findsOneWidget);

      // Allowed in the system's settings, meanwhile.
      system
        ..battery = true
        ..notice = true;
      await leave(tester);
      await comeBack(tester);
      expect(find.textContaining('may delay messages'), findsNothing);

      // The notice that Android wants, until it is turned off there.
      await tester.tap(find.text('Hide the fixed notice'));
      expect(system.noticeSettings, 1);
      system.notice = false;
      await leave(tester);
      await comeBack(tester);
      expect(find.text('Hide the fixed notice'), findsNothing);
      await tester.tap(find.byType(Switch));
      await tester.pumpAndSettle();
      expect(system.on, isFalse);
    });

    testWidgets('a full disk does not cause endless attempts', (tester) async {
      final tacita = await start(tester, (tacita) {
        friends(tacita);
        tacita.unread['Bob'] = 1;
        tacita.readOnly = true;
      });
      await tester.tap(find.text('Bob'));
      await tester.pumpAndSettle();
      expect(tacita.unread, {'Bob': 1});
    });
  });

  testWidgets('messages are sent, received and marked while waiting', (
    tester,
  ) async {
    final tacita = await start(tester, (tacita) {
      tacita.add('Bob', ChatState.ready, ['ciao'.from(outgoing: false)]);
    });
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), '  eccomi  ');
    await tester.pump();
    await tester.tap(find.byTooltip('Send'));
    await tester.pumpAndSettle();
    expect(tacita.sent, ['eccomi']);
    expect(find.text('eccomi'), findsOneWidget);
    expect(find.byIcon(Icons.schedule), findsOneWidget);

    final messages = tacita.messageLists['Bob']!;
    messages[0] = 'eccomi'.from(outgoing: true);
    messages.insert(0, 'come va?'.from(outgoing: false));
    tacita.update(AppUpdate.chats);
    await tester.pumpAndSettle();
    expect(find.byIcon(Icons.schedule), findsNothing);
    final older = tester.getCenter(find.text('eccomi'));
    expect(tester.getCenter(find.text('come va?')).dy, greaterThan(older.dy));
  });

  testWidgets('a text that cannot be sent stays in the field', (tester) async {
    final tacita = await start(tester, (tacita) {
      tacita.add('Bob', ChatState.ready);
    });
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    tacita.failure = Problem.messageTooLong;
    await tester.enterText(find.byType(TextField), 'long');
    await tester.pump();
    await tester.tap(find.byTooltip('Send'));
    await tester.pumpAndSettle();
    expect(find.textContaining('too long'), findsOneWidget);
    expect(find.text('long'), findsOneWidget);
  });

  testWidgets('older messages load while scrolling', (tester) async {
    await start(tester, (tacita) {
      tacita.add('Bob', ChatState.ready, [
        for (var i = 0; i < 250; i++) 'number $i'.from(outgoing: i.isEven),
      ]);
    });
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    expect(find.text('number 0'), findsOneWidget);
    await tester.scrollUntilVisible(
      find.text('number 249'),
      400,
      scrollable: find.byType(Scrollable).first,
      maxScrolls: 200,
    );
  });

  testWidgets('connection problems are shown until they end', (tester) async {
    final tacita = await start(tester, (tacita) {
      tacita.add('Bob', ChatState.ready);
    });
    tacita.update(AppUpdate.offline);
    await tester.pumpAndSettle();
    expect(find.textContaining('Offline'), findsOneWidget);
    tacita.update(AppUpdate.wrongRelay);
    await tester.pumpAndSettle();
    expect(find.textContaining('Something else is answering'), findsOneWidget);
    tacita.update(AppUpdate.online);
    tacita.update(AppUpdate.notSaved);
    await tester.pumpAndSettle();
    expect(find.textContaining('cannot save messages'), findsOneWidget);
    tacita.update(AppUpdate.chats);
    await tester.pumpAndSettle();
    expect(find.textContaining('cannot save messages'), findsNothing);
  });

  testWidgets('returning to the app looks for messages', (tester) async {
    final tacita = await start(tester);
    final refreshes = tacita.refreshes;
    await leave(tester);
    expect(tacita.idle, isTrue);
    await comeBack(tester);
    expect(tacita.refreshes, refreshes + 1);
    expect(tacita.idle, isFalse);
  }, skip: inBrowser);

  testWidgets('a chat can be renamed and shows both codes', (tester) async {
    await start(tester, (tacita) => tacita.add('Bob', ChatState.ready));
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Details'));
    await tester.pumpAndSettle();
    expect(find.textContaining('11'), findsOneWidget);
    expect(find.textContaining('33'), findsOneWidget);
    await tester.enterText(find.byType(TextField).first, 'Roberto');
    await tester.tap(find.byTooltip('Save').first);
    await tester.pumpAndSettle();
    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(find.text('Roberto'), findsOneWidget);
  });

  testWidgets('the name a person gives is used until another is chosen', (
    tester,
  ) async {
    final tacita = await start(tester, (tacita) {
      tacita.add('', ChatState.ready);
      tacita.theirNames[''] = 'Bob';
    });
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Details'));
    await tester.pumpAndSettle();
    expect(find.textContaining('call themselves “Bob”'), findsOneWidget);
    await tester.enterText(find.byType(TextField).last, 'Alice');
    await tester.tap(find.byTooltip('Save').last);
    await tester.pumpAndSettle();
    expect(tacita.yourNames, {'': 'Alice'});
    await tester.enterText(find.byType(TextField).first, 'Roberto');
    await tester.tap(find.byTooltip('Save').first);
    await tester.pumpAndSettle();
    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(find.text('Roberto'), findsOneWidget);
    expect(find.text('Bob'), findsNothing);
  });

  group('deleting', () {
    Future<void> openDetails(WidgetTester tester, String name) async {
      await tester.tap(find.text(name));
      await tester.pumpAndSettle();
      await tester.tap(find.byTooltip('Details'));
      await tester.pumpAndSettle();
    }

    Future<void> press(WidgetTester tester, String button) async {
      if (find.text(button).evaluate().isEmpty) {
        await tester.dragUntilVisible(
          find.text(button),
          find.byType(PageList),
          const Offset(0, -100),
        );
        await tester.pumpAndSettle();
      }
      await tester.ensureVisible(find.text(button).last);
      await tester.tap(find.text(button).last);
      await tester.pumpAndSettle();
    }

    testWidgets('a chat asks first and takes its notification along', (
      tester,
    ) async {
      final system = FakeSystem()..on = true;
      final tacita = await start(
        tester,
        (tacita) => tacita
          ..add('Bob', ChatState.ready, ['ciao'.from(outgoing: false)])
          ..add('Marta', ChatState.ready),
        const Size(360, 780),
        system,
      );
      await openDetails(tester, 'Bob');
      await press(tester, 'Delete chat');
      await press(tester, 'Cancel');
      expect(tacita.chatList, hasLength(2));

      // A notification is left from a moment ago.
      system.shown['Bob'] = 1;
      await press(tester, 'Delete chat');
      expect(find.textContaining('keeps their copy'), findsOneWidget);
      await press(tester, 'Delete');
      expect(tacita.chatList.single.name, 'Marta');
      expect(find.widgetWithText(AppBar, 'Tacita'), findsOneWidget);
      expect(find.text('Bob'), findsNothing);
      expect(system.shown, isEmpty);
    });

    testWidgets('an invite is explained in its own words', (tester) async {
      final tacita = await start(
        tester,
        (tacita) => tacita.add('Bob', ChatState.invited),
      );
      await openDetails(tester, 'Bob');
      await press(tester, 'Delete invite');
      expect(find.textContaining('Nobody will be able'), findsOneWidget);
      await press(tester, 'Delete');
      expect(tacita.chatList, isEmpty);
      expect(find.text('No chats yet'), findsOneWidget);
    });

    testWidgets('a failure is explained and leaves the chat', (tester) async {
      final tacita = await start(
        tester,
        (tacita) => tacita.add('Bob', ChatState.ready),
      );
      await openDetails(tester, 'Bob');
      tacita.failure = Problem.storage;
      await press(tester, 'Delete chat');
      await press(tester, 'Delete');
      expect(find.textContaining('could not save or read'), findsOneWidget);
      expect(tacita.chatList, hasLength(1));
    });

    testWidgets('a chat deleted by the other person can only be read', (
      tester,
    ) async {
      final tacita = await start(
        tester,
        (tacita) =>
            tacita.add('Bob', ChatState.ready, ['ciao'.from(outgoing: false)]),
      );
      await tester.tap(find.text('Bob'));
      await tester.pumpAndSettle();
      expect(find.byType(TextField), findsOneWidget);
      tacita.chatList.clear();
      tacita.add('Bob', ChatState.closed, ['ciao'.from(outgoing: false)]);
      tacita.update(AppUpdate.chats);
      await tester.pumpAndSettle();
      expect(find.byType(TextField), findsNothing);
      expect(find.text('ciao'), findsOneWidget);
      expect(find.textContaining('use a new invite'), findsOneWidget);
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(find.text('The other person deleted this chat'), findsOneWidget);
    });
  });

  testWidgets('a failed start is explained and can be repeated', (
    tester,
  ) async {
    var attempts = 0;
    Future<Tacita> open() async {
      attempts++;
      if (attempts == 1) throw PlatformException(code: 'keystore');
      return FakeTacita();
    }

    await tester.pumpWidget(TacitaApp(open: open));
    await tester.pumpAndSettle();
    expect(find.textContaining('does not give back the key'), findsOneWidget);
    await tester.tap(find.text('Try again'));
    await tester.pumpAndSettle();
    expect(find.text('No chats yet'), findsOneWidget);
  });

  testWidgets('large text fits on a small screen in both languages', (
    tester,
  ) async {
    tester.platformDispatcher.textScaleFactorTestValue = 1.6;
    addTearDown(tester.platformDispatcher.clearAllTestValues);
    for (final locale in const [Locale('en'), Locale('it')]) {
      tester.platformDispatcher.localesTestValue = [locale];
      await tester.pumpWidget(const SizedBox());
      await start(tester, null, const Size(320, 568));
      await tester.ensureVisible(find.byType(FilledButton));
      await tester.pump();
      await tester.tap(find.byType(FilledButton));
      await tester.pumpAndSettle();
    }
    // An overflow fails the test by itself.
  });

  test('every problem has its own explanation', () {
    final strings = lookupStrings(const Locale('en'));
    final texts = {
      for (final problem in Problem.values) explain(problem, strings),
    };
    expect(texts, hasLength(Problem.values.length));
    expect(texts, isNot(contains(strings.problemUnexpected)));
  });

  test('every text is translated', () {
    Set<String> keys(String language) {
      final file = File('lib/l10n/app_$language.arb').readAsStringSync();
      final json = jsonDecode(file) as Map<String, dynamic>;
      return json.keys.where((key) => !key.startsWith('@')).toSet();
    }

    expect(keys('it'), keys('en'));
  });
}
