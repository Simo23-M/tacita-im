import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/rust/api.dart';
import 'package:tacita/src/screens/call.dart';

import 'fake.dart';
import 'fake_system.dart';

/// Calls, from the first ring to what remains in the chat.
void main() {
  late FakeSystem system;
  late FakeCalls calls;
  setUp(() {
    TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    system = FakeSystem();
    calls = system.calls;
  });

  /// Not until it settles: the time of the call never stops.
  Future<void> settle(WidgetTester tester) async {
    for (var frame = 0; frame < 5; frame++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<void> tap(WidgetTester tester, Finder finder) async {
    await tester.tap(finder);
    await settle(tester);
  }

  /// A round button, by the name below it.
  Finder button(String name) => find.descendant(
    of: find.ancestor(of: find.text(name), matching: find.byType(Column)).first,
    matching: find.byType(IconButton),
  );

  Future<FakeTacita> open(
    WidgetTester tester, {
    List<ChatMessage> messages = const [],
    Size size = const Size(360, 780),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita()
      ..add('Bob', ChatState.ready, messages)
      ..add('Marta', ChatState.ready);
    await tester.pumpWidget(
      TacitaApp(open: () async => tacita, system: system.attach(tester)),
    );
    await tester.pumpAndSettle();
    return tacita;
  }

  Future<void> change(
    WidgetTester tester,
    FakeTacita tacita,
    CallPhase phase, {
    String chat = 'Bob',
    bool outgoing = true,
    bool weak = false,
    int talked = 0,
    Problem? problem,
  }) async {
    tacita.setCall(
      chat,
      phase,
      outgoing: outgoing,
      weak: weak,
      talked: talked,
      problem: problem,
    );
    await settle(tester);
  }

  void leave(WidgetTester tester) {
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.paused,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
  }

  void comeBack(WidgetTester tester) {
    for (final state in [
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
  }

  testWidgets('a call that is answered', (tester) async {
    final tacita = await open(tester);
    await tap(tester, find.text('Bob'));
    await tap(tester, find.byTooltip('Call'));
    expect(tacita.callChanges, ['call Bob']);
    expect(find.text('Looking for their device…'), findsOne);
    expect((calls.doing, calls.covers), ('start', true));

    await change(tester, tacita, CallPhase.ringing);
    expect(find.text('Ringing…'), findsOne);
    // Nobody hears this device before they answer.
    expect(calls.doing, 'start');

    await change(tester, tacita, CallPhase.talking, talked: 61);
    expect(calls.doing, 'talk');
    expect(find.text('1:01'), findsOne);
    await tester.pump(const Duration(seconds: 1));
    await tap(tester, button('Mute'));
    expect(find.text('Muted'), findsOne);
    await tap(tester, button('Mute'));
    await tap(tester, button('Speaker'));
    expect(calls.loud, isTrue);
    expect(tacita.callChanges, ['call Bob', 'mute', 'unmute']);
    await change(tester, tacita, CallPhase.talking, weak: true, talked: 70);
    expect(find.text('Weak connection…'), findsOne);

    // They hang up.
    await change(tester, tacita, CallPhase.hungUp, talked: 75);
    expect(find.text('Call ended'), findsOne);
    expect(find.text('1:15'), findsOne);
    expect((calls.doing, calls.covers), (null, false));
    await tester.pump(const Duration(seconds: 3));
    expect(find.byType(CallScreen), findsNothing);
    // In the chat as before.
    expect(find.byType(TextField), findsOne);
  });

  testWidgets('hanging up closes at once', (tester) async {
    final tacita = await open(tester);
    await tap(tester, find.text('Bob'));
    await tap(tester, find.byTooltip('Call'));
    await tap(tester, button('Hang up'));
    expect(tacita.callChanges, ['call Bob', 'hang up']);
    expect(find.byType(CallScreen), findsNothing);
    expect(find.textContaining('On a call'), findsNothing);
    await change(tester, tacita, CallPhase.unanswered);
    expect(find.byType(CallScreen), findsNothing);
    expect(calls.doing, isNull);
    // Another call begins as the first.
    await tap(tester, find.byTooltip('Call'));
    expect(find.byType(CallScreen), findsOne);
    expect(calls.doing, 'start');
    await change(tester, tacita, CallPhase.unanswered);
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('every ending has its words', (tester) async {
    final tacita = await open(tester);
    for (final (phase, words) in [
      (CallPhase.unanswered, 'No answer'),
      (CallPhase.declined, 'Call declined'),
      (CallPhase.busy, 'They are on another call'),
      (CallPhase.lost, 'Connection lost'),
    ]) {
      await change(tester, tacita, CallPhase.ringing);
      await change(tester, tacita, phase);
      expect(find.text(words), findsOne, reason: '$phase');
      await tester.pump(const Duration(seconds: 3));
      expect(find.byType(CallScreen), findsNothing);
    }
    // With a reason it stays until it has been read.
    await change(tester, tacita, CallPhase.reaching);
    await change(tester, tacita, CallPhase.failed, problem: Problem.oldRelay);
    await tester.pump(const Duration(seconds: 10));
    expect(find.textContaining('relay'), findsOne);
    await tap(tester, find.text('Close'));
    expect(find.byType(CallScreen), findsNothing);
  });

  testWidgets('a call that arrives can be answered', (tester) async {
    final tacita = await open(tester);
    await change(tester, tacita, CallPhase.ringing, outgoing: false);
    expect(find.text('Incoming call'), findsOne);
    expect(find.text('Bob'), findsNWidgets(2));
    // Whoever looks at the app needs no notification.
    expect((calls.doing, calls.notice), ('ring', null));
    expect(find.text('Back to the chats'), findsNothing);

    await tap(tester, button('Answer'));
    expect(tacita.callChanges, ['answer']);
    // Before the core opens the line.
    expect(calls.asked, containsAllInOrder(['ring', 'allow', 'start']));
    // The core may still say something about the ringing.
    await change(tester, tacita, CallPhase.ringing, outgoing: false);
    expect(calls.doing, 'start');
    await change(tester, tacita, CallPhase.talking, outgoing: false);
    expect(calls.doing, 'talk');
    await change(tester, tacita, CallPhase.hungUp, outgoing: false, talked: 1);
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('a call that arrives can be declined', (tester) async {
    final tacita = await open(tester);
    await change(tester, tacita, CallPhase.ringing, outgoing: false);
    await tap(tester, button('Decline'));
    expect(tacita.callChanges, ['hang up']);
    await change(tester, tacita, CallPhase.declined, outgoing: false);
    expect(find.byType(CallScreen), findsNothing);
    expect(calls.doing, isNull);
  });

  testWidgets('a call rings outside of the app', (tester) async {
    system.on = true;
    final tacita = await open(tester);
    leave(tester);
    tacita.messageLists['Bob']!.insert(
      0,
      pastCall(CallOutcome.unanswered, outgoing: false),
    );
    tacita.unread['Bob'] = 1;
    await change(tester, tacita, CallPhase.ringing, outgoing: false);
    expect((calls.doing, calls.notice, calls.covers), ('ring', 'Bob', true));
    // It has not been missed yet.
    expect(system.shown, isEmpty);
    // Looking at the app, and away again.
    comeBack(tester);
    await settle(tester);
    expect((calls.doing, calls.notice), ('ring', null));
    // The call covers the chat: nothing has been read.
    expect(tacita.unread['Bob'], 1);
    leave(tester);
    await settle(tester);
    expect(calls.notice, 'Bob');

    // They give up.
    await change(tester, tacita, CallPhase.unanswered, outgoing: false);
    expect((calls.doing, calls.notice), (null, null));
    expect(system.shown, {'Bob': 1});
    expect(system.missed, {'Bob'});
    comeBack(tester);
    await settle(tester);
    expect(find.byType(CallScreen), findsNothing);
    expect(find.text('Missed call'), findsOne);
  });

  testWidgets('the notification answers and declines', (tester) async {
    final tacita = await open(tester);
    // There is nothing to answer.
    await calls.press(tester, 'answer');
    await calls.press(tester, 'decline');
    expect(tacita.callChanges, isEmpty);
    await change(tester, tacita, CallPhase.ringing, outgoing: false);
    await calls.press(tester, 'answer');
    expect(tacita.callChanges, ['answer']);
    await change(tester, tacita, CallPhase.talking, outgoing: false);
    await calls.press(tester, 'decline');
    expect(tacita.callChanges, ['answer', 'hang up']);
    await change(tester, tacita, CallPhase.hungUp, outgoing: false);
  });

  testWidgets('without a microphone there are no calls', (tester) async {
    final tacita = await open(tester);
    calls.allowed = false;
    await tap(tester, find.text('Bob'));
    await tap(tester, find.byTooltip('Call'));
    expect(tacita.callChanges, isEmpty);
    expect(find.textContaining('cannot use the microphone'), findsOne);
    await tester.pump(const Duration(seconds: 10));
    await settle(tester);

    await change(tester, tacita, CallPhase.ringing, outgoing: false);
    await tap(tester, button('Answer'));
    expect(tacita.callChanges, ['hang up']);
    await change(tester, tacita, CallPhase.declined, outgoing: false);
    expect(find.textContaining('cannot use the microphone'), findsOne);
    await tap(tester, find.text('Close'));

    // Allowed, but something else is using it.
    calls
      ..allowed = true
      ..microphone = false;
    await change(tester, tacita, CallPhase.talking);
    expect(tacita.callChanges, ['hang up', 'hang up']);
    await change(tester, tacita, CallPhase.hungUp);
    expect(find.textContaining('cannot use the microphone'), findsOne);

    // The next call has nothing to do with it, and can be put aside.
    calls.microphone = true;
    await change(tester, tacita, CallPhase.talking);
    expect(find.textContaining('cannot use the microphone'), findsNothing);
    await tap(tester, button('Hang up'));
    await change(tester, tacita, CallPhase.hungUp);
    await change(tester, tacita, CallPhase.talking);
    await tap(tester, find.text('Back to the chats'));
    expect(find.text('On a call with Bob'), findsOne);
    await change(tester, tacita, CallPhase.hungUp);
  });

  testWidgets('they can give up while the phone asks for the microphone', (
    tester,
  ) async {
    final tacita = await open(tester);
    await change(tester, tacita, CallPhase.ringing, outgoing: false);
    final asking = calls.asking = Completer();
    await tap(tester, button('Answer'));
    await change(tester, tacita, CallPhase.unanswered, outgoing: false);
    // Someone else calls in the meantime, and must not be answered.
    await change(
      tester,
      tacita,
      CallPhase.ringing,
      chat: 'Marta',
      outgoing: false,
    );
    asking.complete();
    await settle(tester);
    expect(tacita.callChanges, isEmpty);
    expect(calls.doing, 'ring');
    await change(
      tester,
      tacita,
      CallPhase.unanswered,
      chat: 'Marta',
      outgoing: false,
    );
  });

  testWidgets('the app can be used during a call', (tester) async {
    final tacita = await open(tester);
    await tap(tester, find.text('Bob'));
    await tester.enterText(find.byType(TextField), 'half a');
    await tap(tester, find.byTooltip('Call'));
    // The keyboard does not write in the chat below.
    final field = tester.state<EditableTextState>(find.byType(EditableText));
    expect(field.widget.focusNode.hasFocus, isFalse);
    await change(tester, tacita, CallPhase.talking, talked: 5);
    // A locked phone shows the call and nothing else.
    calls.unlocks = false;
    await tap(tester, find.text('Back to the chats'));
    expect(find.byType(CallScreen), findsOne);
    calls.unlocks = true;
    await tester.binding.handlePopRoute();
    await settle(tester);
    expect(find.byType(CallScreen), findsNothing);
    expect(calls.covers, isFalse);
    expect(calls.doing, 'talk');
    // What was being written is still there, and the chat is still open.
    expect(find.text('half a'), findsOne);
    expect(find.text('On a call with Bob'), findsOne);
    // The microphone is busy.
    await tester.enterText(find.byType(TextField), '');
    await tester.pump();
    await tap(tester, find.byTooltip('Record a voice message'));
    expect(system.media.recording, isFalse);
    expect(find.text('There is already a call.'), findsOne);

    await tap(tester, find.text('On a call with Bob'));
    expect(find.byType(CallScreen), findsOne);
    expect(calls.covers, isTrue);
    await change(tester, tacita, CallPhase.hungUp, talked: 9);
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('a device that fails does not stop the call', (tester) async {
    final tacita = await open(tester);
    calls.broken = 'ring';
    await change(tester, tacita, CallPhase.ringing, outgoing: false);
    expect(tester.takeException(), isA<PlatformException>());
    calls.broken = 'start';
    await tap(tester, button('Answer'));
    expect(tester.takeException(), isA<PlatformException>());
    expect(tacita.callChanges, ['answer']);
    await change(tester, tacita, CallPhase.talking, outgoing: false);
    expect(calls.doing, 'talk');
    await change(tester, tacita, CallPhase.hungUp, outgoing: false, talked: 1);
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('a call stops a voice message', (tester) async {
    final tacita = await open(tester, messages: [fileMessage(FileKind.voice)]);
    await tap(tester, find.text('Bob'));
    await tap(tester, find.byTooltip('Play'));
    expect(system.media.playing, isNotNull);
    await change(tester, tacita, CallPhase.ringing, outgoing: false);
    await tap(tester, button('Answer'));
    expect(system.media.playing, isNull);
    await change(tester, tacita, CallPhase.unanswered, outgoing: false);
  });

  testWidgets('a call ends what is being recorded', (tester) async {
    final tacita = await open(tester);
    await tap(tester, find.text('Bob'));
    await tap(tester, find.byTooltip('Record a voice message'));
    expect(system.media.recording, isTrue);
    await change(
      tester,
      tacita,
      CallPhase.ringing,
      chat: 'Marta',
      outgoing: false,
    );
    // Until they answer it can go on.
    expect(system.media.recording, isTrue);
    await tap(tester, button('Answer'));
    expect(system.media.recording, isFalse);
    await change(tester, tacita, CallPhase.unanswered, outgoing: false);
  });

  testWidgets('what arrives behind a call has not been read', (tester) async {
    final tacita = await open(tester);
    await tap(tester, find.text('Bob'));
    await change(tester, tacita, CallPhase.talking);
    tacita.messageLists['Bob']!.add('are you there?'.from(outgoing: false));
    tacita.unread['Bob'] = 1;
    tacita.update(AppUpdate.chats);
    await settle(tester);
    expect(tacita.unread, {'Bob': 1});
    await tap(tester, find.text('Back to the chats'));
    expect(tacita.unread, isEmpty);
    await change(tester, tacita, CallPhase.hungUp);
  });

  testWidgets('one call takes the place of another', (tester) async {
    final tacita = await open(tester);
    await change(tester, tacita, CallPhase.talking);
    await tap(tester, button('Mute'));
    await tap(tester, button('Speaker'));
    // Bob's phone has started again, and calls.
    await change(tester, tacita, CallPhase.ringing, outgoing: false);
    expect(calls.asked, containsAllInOrder(['talk', 'stop', 'ring']));
    expect(find.text('Incoming call'), findsOne);
    await tap(tester, button('Answer'));
    await change(tester, tacita, CallPhase.talking, outgoing: false);
    expect(find.text('Muted'), findsNothing);
    // The device has started from nothing too.
    await tap(tester, button('Speaker'));
    expect(calls.loud, isTrue);
    await change(tester, tacita, CallPhase.hungUp, outgoing: false, talked: 1);
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('two calls that cross become one', (tester) async {
    final tacita = await open(tester);
    await change(tester, tacita, CallPhase.reaching);
    await tap(tester, button('Mute'));
    await change(tester, tacita, CallPhase.talking, outgoing: false);
    expect(calls.asked, isNot(contains('ring')));
    expect(calls.doing, 'talk');
    expect(find.text('Muted'), findsOne);
    await change(tester, tacita, CallPhase.hungUp, outgoing: false, talked: 1);
    await tester.pump(const Duration(seconds: 3));
  });

  testWidgets('the chat remembers', (tester) async {
    await open(
      tester,
      messages: [
        pastCall(CallOutcome.unanswered, outgoing: false),
        pastCall(CallOutcome.unanswered),
        pastCall(CallOutcome.declined),
        pastCall(CallOutcome.busy),
        pastCall(CallOutcome.answered, talked: 125),
        pastCall(CallOutcome.answered),
      ],
    );
    expect(find.text('Missed call'), findsOne);
    await tap(tester, find.text('Bob'));
    for (final text in [
      'Missed call',
      'Voice call, no answer',
      'Voice call, declined',
      'Voice call, busy',
      'Voice call, 2:05',
      'Voice call',
    ]) {
      expect(find.textContaining(RegExp('^$text · ')), findsOne, reason: text);
    }
    expect(find.byIcon(Icons.call_missed), findsOne);
  });

  testWidgets('only two people can call each other', (tester) async {
    final tacita = await open(tester);
    tacita
      ..add('Closed', ChatState.closed)
      ..add('Shop', ChatState.ready)
      ..companies['Shop'] = const Company(domain: 'shop.example', proven: true)
      ..addGroup('Friends', groupOf())
      ..update(AppUpdate.chats);
    await tester.pumpAndSettle();
    for (final chat in ['Closed', 'Shop', 'Friends']) {
      await tap(tester, find.widgetWithText(ListTile, chat));
      expect(find.byTooltip('Details'), findsOne, reason: chat);
      expect(find.byTooltip('Call'), findsNothing, reason: chat);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
    }
  });

  testWidgets(
    'on a computer the call covers the list too',
    variant: TargetPlatformVariant.only(TargetPlatform.linux),
    (tester) async {
      final tacita = await open(tester, size: const Size(1000, 700));
      await change(tester, tacita, CallPhase.ringing, outgoing: false);
      expect(tester.getSize(find.byType(CallScreen)), const Size(1000, 700));
      await tap(tester, button('Answer'));
      await change(tester, tacita, CallPhase.talking, outgoing: false);
      // It has no ear to stay near to.
      expect(find.text('Speaker'), findsNothing);
      await change(
        tester,
        tacita,
        CallPhase.hungUp,
        outgoing: false,
        talked: 1,
      );
      await tester.pump(const Duration(seconds: 3));
    },
  );

  testWidgets('nothing overflows with large texts', (tester) async {
    tester.platformDispatcher.textScaleFactorTestValue = 2;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    final tacita = await open(tester, size: const Size(320, 480));
    await change(tester, tacita, CallPhase.ringing, outgoing: false);
    await change(tester, tacita, CallPhase.talking, weak: true, talked: 4000);
    expect(tester.takeException(), isNull);
    await change(tester, tacita, CallPhase.hungUp, talked: 4001);
    await tester.pump(const Duration(seconds: 3));
  });
}
