import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/playback.dart';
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
      TacitaApp(open: () async => tacita.opened, system: system.attach(tester)),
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
    bool films = false,
    bool sees = false,
    List<CallPerson>? people,
    NoCamera? noCamera,
    Problem? problem,
  }) async {
    tacita.setCall(
      chat,
      phase,
      people: people,
      outgoing: outgoing,
      weak: weak,
      talked: talked,
      films: films,
      sees: sees,
      noCamera: noCamera,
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

  Future<void> end(WidgetTester tester, FakeTacita tacita) async {
    await change(tester, tacita, CallPhase.hungUp, talked: 9);
    await tester.pump(const Duration(seconds: 3));
    expect(system.video.filming, isNull);
    expect(system.video.looking, isFalse);
    expect(calls.watched, isFalse);
    expect(find.byType(Texture), findsNothing);
  }

  testWidgets('a video call', (tester) async {
    final video = system.video;
    final tacita = await open(tester);
    await tap(tester, find.text('Bob'));
    await tap(tester, find.byTooltip('Video call'));
    expect(tacita.callChanges, ['video call Bob', 'film']);
    expect(calls.watches, 1);
    // One checks one's hair while it rings.
    expect((video.filming, calls.watched), ('front', true));
    expect(find.byType(Texture), findsNothing);
    await video.show(tester, 'filmed', const Size(480, 640));
    expect(tester.getSize(find.byType(Texture)), const Size(480, 640));
    expect(tester.getRect(find.byType(ClipRRect)).size, const Size(102, 136));

    await change(tester, tacita, CallPhase.talking, films: true, sees: true);
    expect(tacita.callChanges.skip(2), ['look']);
    // Not black while the first picture is on its way.
    expect(find.byType(Texture), findsOne);
    expect(find.text('Speaker'), findsNothing);
    await video.show(tester, 'seen', const Size(480, 640));
    expect(find.byType(Texture), findsNWidgets(2));
    // Only one's own is a mirror.
    final flips = tester.widgetList<Transform>(
      find.ancestor(of: find.byType(Texture), matching: find.byType(Transform)),
    );
    expect(flips.where((it) => it.transform.entry(0, 0) == -1), hasLength(1));
    expect(find.text('Speaker'), findsNothing);

    // A tap shows only the pictures, and another brings everything back.
    await tester.tapAt(const Offset(180, 400));
    await settle(tester);
    expect(find.text('Hang up'), findsNothing);
    final corner = find.byType(ClipRRect);
    expect(tester.getTopLeft(corner).dy, 16);
    // Something wrong is seen anyway, and nothing is on top of it.
    await change(
      tester,
      tacita,
      CallPhase.talking,
      films: true,
      sees: true,
      weak: true,
    );
    expect(find.text('Hang up'), findsOne);
    expect(tester.getTopLeft(corner).dy, 128 + 16);
    await change(tester, tacita, CallPhase.talking, films: true, sees: true);
    expect(find.text('Hang up'), findsNothing);
    await tester.tapAt(const Offset(180, 400));
    await settle(tester);

    await tap(tester, button('Turn'));
    expect(video.filming, 'back');
    // Its place is not known yet.
    expect(find.byType(Texture), findsOne);
    await video.show(tester, 'filmed', const Size(640, 480));
    expect(find.byType(Texture), findsNWidgets(2));
    await tap(tester, button('Camera'));
    expect((video.filming, tacita.callChanges.last), (null, 'stop filming'));
    expect(find.byType(Texture), findsOne);
    await tap(tester, button('Camera'));
    expect(video.filming, 'back');

    // They stop.
    await change(tester, tacita, CallPhase.talking, sees: true);
    expect((video.looking, tacita.callChanges.last), (false, 'look away'));
    final own = tester.widgetList(find.byType(Texture)).length;
    await change(tester, tacita, CallPhase.talking, films: true, sees: true);
    expect(video.looking, isTrue);
    expect(find.byType(Texture), findsNWidgets(own));
    await change(tester, tacita, CallPhase.talking, sees: true);
    expect(calls.watched, isTrue);
    await tap(tester, button('Camera'));
    expect(calls.watched, isFalse);
    expect(find.text('Speaker'), findsOne);
    await end(tester, tacita);
  });

  testWidgets('a picture fills the screen if little is lost', (tester) async {
    final tacita = await open(tester);
    await change(tester, tacita, CallPhase.talking, films: true, sees: true);
    // Nobody watches with the phone at their ear.
    expect(find.text('Speaker'), findsNothing);
    for (final (size, fit) in [
      (const Size(480, 640), BoxFit.cover),
      (const Size(640, 360), BoxFit.contain),
      (const Size(100, 640), BoxFit.contain),
    ]) {
      await system.video.show(tester, 'seen', size);
      await settle(tester);
      expect(tester.widget<VideoFrame>(find.byType(VideoFrame)).fit, fit);
    }
    await end(tester, tacita);
  });

  testWidgets('a picture can come before its place', (tester) async {
    system.video.early = true;
    final tacita = await open(tester);
    await change(tester, tacita, CallPhase.talking, films: true, sees: true);
    await tap(tester, button('Camera'));
    expect(find.byType(Texture), findsNWidgets(2));
    await end(tester, tacita);
  });

  testWidgets('a slow camera does not hide the other', (tester) async {
    final video = system.video;
    video.opening = Completer();
    final tacita = await open(tester);
    await change(tester, tacita, CallPhase.talking, sees: true);
    await tap(tester, button('Camera'));
    await change(tester, tacita, CallPhase.talking, films: true, sees: true);
    expect((video.filming, video.looking), (null, true));
    video.opening!.complete();
    await settle(tester);
    expect(video.filming, 'front');
    await end(tester, tacita);
  });

  testWidgets('a camera is closed when nobody sees the call', (tester) async {
    final video = system.video;
    final tacita = await open(tester);
    await change(tester, tacita, CallPhase.talking, films: true, sees: true);
    await tap(tester, button('Camera'));
    await video.show(tester, 'seen', const Size(480, 640));
    expect((video.filming, video.looking), ('front', true));

    await tap(tester, find.text('Back to the chats'));
    expect((video.filming, video.looking, calls.watched), (null, false, false));
    await tap(tester, find.text('On a call with Bob'));
    expect(
      (video.filming, video.looking, calls.watched),
      ('front', true, true),
    );
    leave(tester);
    await settle(tester);
    expect((video.filming, video.looking), (null, false));
    comeBack(tester);
    await settle(tester);
    expect((video.filming, video.looking), ('front', true));
    // At once, without waiting for the core.
    await video.show(tester, 'seen', const Size(480, 640));
    await tap(tester, button('Hang up'));
    expect((video.filming, video.looking), (null, false));
    await end(tester, tacita);
    // The next one begins without.
    await change(tester, tacita, CallPhase.talking, sees: true);
    expect(video.filming, isNull);
    await end(tester, tacita);
  });

  testWidgets('a video call that arrives', (tester) async {
    final video = system.video;
    final tacita = await open(tester);
    for (final (answer, filming) in [
      ('Voice only', null),
      ('With video', 'front'),
    ]) {
      await change(
        tester,
        tacita,
        CallPhase.ringing,
        outgoing: false,
        films: true,
      );
      expect(find.text('Incoming video call'), findsOne);
      expect(calls.withVideo, isTrue);
      // Nobody is seen before an answer, in either direction.
      expect((video.filming, video.looking), (null, false));
      await tap(tester, button(answer));
      expect(tacita.callChanges, contains('answer'));
      expect((video.filming, video.looking), (null, false));
      await change(
        tester,
        tacita,
        CallPhase.talking,
        outgoing: false,
        films: true,
        sees: true,
      );
      expect((video.filming, video.looking), (filming, true));
      await end(tester, tacita);
    }
  });

  testWidgets('no camera opens by itself', (tester) async {
    final tacita = await open(tester);
    await tap(tester, find.text('Bob'));
    await tap(tester, find.byTooltip('Video call'));
    expect(system.video.filming, 'front');
    await end(tester, tacita);
    // The one before does not count.
    for (final phase in [CallPhase.ringing, CallPhase.talking]) {
      await change(
        tester,
        tacita,
        phase,
        chat: 'Marta',
        outgoing: false,
        films: true,
        sees: true,
      );
      expect(system.video.filming, isNull);
    }
    await end(tester, tacita);
  });

  testWidgets('an old app cannot see', (tester) async {
    final video = system.video;
    final tacita = await open(tester);
    await tap(tester, find.text('Bob'));
    await tap(tester, find.byTooltip('Video call'));
    await change(tester, tacita, CallPhase.talking);
    expect(video.filming, 'front', reason: 'it may not have said it yet');
    await tester.pump(const Duration(seconds: 5));
    await settle(tester);
    expect(video.filming, isNull);
    expect(find.textContaining('too old for video'), findsOne);
    expect(tester.widget<IconButton>(button('Camera')).onPressed, isNull);
    await change(tester, tacita, CallPhase.hungUp, talked: 9);
    expect(find.textContaining('too old for video'), findsNothing);
    await end(tester, tacita);
    // The next one may be newer.
    await tap(tester, find.byTooltip('Video call'));
    expect(find.textContaining('too old for video'), findsNothing);
    await change(tester, tacita, CallPhase.talking);
    expect(video.filming, 'front');
    await end(tester, tacita);
  });

  testWidgets('a permission is for the call that asked', (tester) async {
    final video = system.video..asking = Completer();
    final tacita = await open(tester);
    await change(tester, tacita, CallPhase.talking, sees: true);
    await tap(tester, button('Camera'));
    await end(tester, tacita);
    await change(tester, tacita, CallPhase.talking, chat: 'Marta', sees: true);
    video.asking!.complete();
    await settle(tester);
    expect(video.filming, isNull);
    await end(tester, tacita);
  });

  testWidgets('a new call starts from the front', (tester) async {
    final tacita = await open(tester);
    await tap(tester, find.text('Bob'));
    await tap(tester, find.byTooltip('Video call'));
    await tap(tester, button('Turn'));
    expect(system.video.filming, 'back');
    await end(tester, tacita);
    await tap(tester, find.byTooltip('Video call'));
    expect(system.video.filming, 'front');
    await end(tester, tacita);
  });

  testWidgets('the app closes during a call', (tester) async {
    final tacita = await open(tester);
    await change(tester, tacita, CallPhase.talking, films: true, sees: true);
    // Nothing is left to do: the test would say so.
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('without a camera the voice goes on', (tester) async {
    final video = system.video;
    final tacita = await open(tester);
    await tap(tester, find.text('Bob'));
    video.allowed = false;
    await tap(tester, find.byTooltip('Video call'));
    expect(tacita.callChanges, isEmpty);
    await tester.pump(const Duration(seconds: 10));
    await settle(tester);
    // Allowed, but something else is using it.
    video
      ..allowed = true
      ..camera = false;
    await tap(tester, find.byTooltip('Video call'));
    expect(tacita.callChanges, ['video call Bob', 'stop filming']);
    expect(find.textContaining('cannot use the camera'), findsOne);
    await change(tester, tacita, CallPhase.talking, sees: true);
    video.camera = true;
    await tap(tester, button('Camera'));
    expect(video.filming, 'front');
    expect(find.textContaining('cannot use the camera'), findsNothing);
    await video.unplug(tester);
    await settle(tester);
    expect((video.filming, tacita.callChanges.last), (null, 'stop filming'));
    expect(find.textContaining('cannot use the camera'), findsOne);
    video.allowed = false;
    await tap(tester, button('Camera'));
    expect(video.filming, isNull);
    await end(tester, tacita);
    expect(tacita.callChanges, isNot(contains('hang up')));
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
      'Call, no answer',
      'Call, declined',
      'Call, busy',
      'Call, 2:05',
      'Call',
    ]) {
      expect(find.textContaining(RegExp('^$text · ')), findsOne, reason: text);
    }
    expect(find.byIcon(Icons.call_missed), findsOne);
  });

  CallPerson person(
    String name, {
    bool muted = false,
    bool films = false,
    bool paused = false,
  }) => CallPerson(
    id: 'id of $name',
    name: name,
    muted: muted,
    films: films,
    paused: paused,
  );

  /// In the chat of a group.
  Future<FakeTacita> openGroup(WidgetTester tester) async {
    final tacita = await open(tester);
    tacita
      ..addGroup('Friends', groupOf())
      ..update(AppUpdate.chats);
    await tester.pumpAndSettle();
    await tap(tester, find.widgetWithText(ListTile, 'Friends'));
    return tacita;
  }

  testWidgets('a group sees each other', (tester) async {
    final tacita = await openGroup(tester);
    final video = system.video;
    Future<void> talk(List<CallPerson> people, {NoCamera? noCamera}) => change(
      tester,
      tacita,
      CallPhase.talking,
      chat: 'Friends',
      people: people,
      noCamera: noCamera,
    );
    await tap(tester, find.byTooltip('Video call'));
    expect(tacita.callChanges, ['video call Friends', 'film']);
    await video.show(tester, 'filmed', const Size(480, 640));
    await talk([]);
    expect(find.text('Waiting for the others…'), findsOne);
    expect(find.byType(Texture), findsOne);

    final bob = person('Bob', films: true);
    await talk([bob, person('Marta', muted: true)]);
    expect(tacita.callChanges.last, 'look id of Bob');
    // His place is there before his picture, and hers has no picture.
    expect(find.text('Bob'), findsOne);
    expect(find.text('You'), findsOne);
    expect(find.text('Marta'), findsOne);
    expect(find.byIcon(Icons.mic_off_outlined), findsOne);
    expect(find.byType(Texture), findsOne);
    await video.show(tester, 'seen', const Size(640, 480));
    expect(find.bySemanticsLabel('Bob on video'), findsOne);
    // One above the other on a phone.
    Offset place(String name) => tester.getCenter(find.text(name));
    expect(place('Bob').dy, lessThan(place('You').dy - 100));
    expect(system.calls.watched, isTrue);

    final marta = person('Marta', films: true);
    await talk([bob, marta]);
    final [first, second] = video.lanes;
    await video.show(tester, 'seen', const Size(480, 640), lane: second);
    expect(find.byType(Texture), findsNWidgets(3));
    tacita.voices = ['id of Marta'];
    await settle(tester);
    expect(find.bySemanticsLabel(RegExp('^Marta\nSpeaking\$')), findsOne);
    await talk([bob, person('Marta', films: true, paused: true)]);
    expect(find.textContaining('Your network is too slow'), findsOne);
    expect(find.byType(Texture), findsNWidgets(2));

    // A tap leaves only the pictures.
    await tester.tapAt(const Offset(180, 400));
    await settle(tester);
    expect(find.text('Leave'), findsNothing);
    await tester.tapAt(const Offset(180, 400));
    await settle(tester);

    await talk([marta]);
    expect(video.lanes, [second]);
    expect(first, isNot(second));
    await tap(tester, button('Camera'));
    expect(video.filming, isNull);
    expect(find.text('You'), findsNothing);
    await talk([person('Marta')]);
    expect(video.lanes, isEmpty);
    expect(find.text('Leave'), findsOne);
    expect(system.calls.watched, isFalse);

    // Off the screen nobody looks.
    await talk([marta]);
    await tap(tester, find.byIcon(Icons.expand_more));
    expect(video.lanes, isEmpty);
    await end(tester, tacita);
  });

  testWidgets('a group can have too many cameras', (tester) async {
    final tacita = await openGroup(tester);
    Future<void> talk(NoCamera? why) => change(
      tester,
      tacita,
      CallPhase.talking,
      chat: 'Friends',
      people: [person('Bob')],
      noCamera: why,
    );
    await tap(tester, find.byTooltip('Call'));
    for (final (why, text) in [
      (NoCamera.tooMany, 'Too many cameras'),
      (NoCamera.oldRelay, 'relay must be updated'),
    ]) {
      await talk(null);
      await tap(tester, button('Camera'));
      expect(system.video.filming, 'front');
      await talk(why);
      expect(find.textContaining(text), findsOne);
      expect(
        (system.video.filming, tacita.callChanges.last),
        (null, 'stop filming'),
      );
    }
    await end(tester, tacita);
  });

  testWidgets('many cameras share the screen', (tester) async {
    final tacita = await openGroup(tester);
    await tap(tester, find.byTooltip('Call'));
    final names = ['Ada', 'Bea', 'Carlo', 'Dino', 'Elsa', 'Furio'];
    await change(
      tester,
      tacita,
      CallPhase.talking,
      chat: 'Friends',
      people: [for (final name in names) person(name, films: true)],
    );
    double x(String name) => tester.getCenter(find.text(name)).dx;
    // Two columns on a phone, and three on something wide.
    expect(
      (x('Ada') < 180, x('Bea') > 180, x('Carlo') < 180),
      (true, true, true),
    );
    tester.view.physicalSize = const Size(780, 360);
    await settle(tester);
    // With room for the buttons too, until a tap.
    expect(find.text('Leave'), findsOne);
    await tester.tapAt(const Offset(390, 180));
    await settle(tester);
    expect(x('Bea'), inInclusiveRange(260, 520));
    expect(x('Dino'), lessThan(260));
    expect(tester.takeException(), isNull);
    await end(tester, tacita);
  });

  testWidgets('a group talks', (tester) async {
    final tacita = await openGroup(tester);
    await tap(tester, find.byTooltip('Call'));
    expect(tacita.callChanges, ['call Friends']);

    Future<void> talk(List<CallPerson> people) => change(
      tester,
      tacita,
      CallPhase.talking,
      chat: 'Friends',
      people: people,
    );
    await talk([]);
    expect(find.text('Waiting for the others…'), findsOne);
    await talk([person('Bob'), person('Marta', muted: true)]);
    expect(find.text('Waiting for the others…'), findsNothing);
    expect(find.text('Bob'), findsOne);
    expect(find.byIcon(Icons.mic_off_outlined), findsOne);
    expect(find.byIcon(Icons.graphic_eq), findsNothing);
    tacita.voices = ['id of Bob'];
    await settle(tester);
    expect(find.bySemanticsLabel('Speaking'), findsOne);
    tacita.voices = [];
    await settle(tester);
    expect(find.bySemanticsLabel('Speaking'), findsNothing);
    await talk([person('Bob')]);
    expect(find.text('Marta'), findsNothing);

    await tap(tester, button('Leave'));
    expect(tacita.callChanges.last, 'hang up');
    expect(find.byType(CallScreen), findsNothing);
  });

  testWidgets('a group rings', (tester) async {
    final tacita = await open(tester);
    tacita
      ..addGroup('Friends', groupOf())
      ..update(AppUpdate.chats);
    await tester.pumpAndSettle();
    Future<void> ring(List<CallPerson> people) => change(
      tester,
      tacita,
      CallPhase.ringing,
      chat: 'Friends',
      outgoing: false,
      people: people,
    );
    await ring([person('Carla')]);
    expect(find.text('Incoming group call'), findsOne);
    expect(find.text('Carla'), findsOne);
    expect(calls.doing, 'ring');
    // It goes on ringing while others enter.
    await ring([person('Carla'), person('Dario')]);
    expect(find.text('Dario'), findsOne);
    await tap(tester, button('Answer'));
    expect(tacita.callChanges, ['answer']);
    await change(
      tester,
      tacita,
      CallPhase.unanswered,
      chat: 'Friends',
      outgoing: false,
      people: [],
    );
    expect(find.byType(CallScreen), findsNothing);
  });

  testWidgets('one can enter later', (tester) async {
    final tacita = await open(tester);
    tacita.addGroup('Friends', groupOf());
    final messages = tacita.messageLists['Friends']!
      ..insertAll(0, [
        pastGroupCall(over: false),
        pastGroupCall(talked: 65),
        pastGroupCall(outgoing: true),
        pastGroupCall(),
      ]);
    tacita.update(AppUpdate.chats);
    await tester.pumpAndSettle();
    expect(find.text('Group call in progress'), findsOne, reason: 'preview');
    await tap(tester, find.widgetWithText(ListTile, 'Friends'));
    for (final text in [
      'Group call in progress',
      'Group call, 1:05',
      'Call, no answer',
      'Missed call',
    ]) {
      expect(find.textContaining(RegExp('^$text · ')), findsOne, reason: text);
    }
    expect(find.byIcon(Icons.call_missed), findsOne);
    expect(tacita.checkedCalls, ['Friends']);
    await tester.pump(const Duration(seconds: 20));
    expect(tacita.checkedCalls, hasLength(2));

    await tap(tester, find.text('Join'));
    expect(tacita.callChanges, ['call Friends']);
    await change(
      tester,
      tacita,
      CallPhase.talking,
      chat: 'Friends',
      people: [person('Bob')],
    );
    await tap(tester, find.text('Back to the chats'));
    final join = find.widgetWithText(FilledButton, 'Join');
    expect(tester.widget<FilledButton>(join).onPressed, isNull);

    messages[0] = pastGroupCall(talked: 9);
    await change(tester, tacita, CallPhase.hungUp, chat: 'Friends', people: []);
    expect(join, findsNothing);
    await tester.pump(const Duration(minutes: 1));
    expect(tacita.checkedCalls, hasLength(2), reason: 'not after the end');
  });

  testWidgets('only people can call each other', (tester) async {
    final tacita = await open(tester);
    tacita
      ..add('Closed', ChatState.closed)
      ..add('Shop', ChatState.ready)
      ..companies['Shop'] = const Company(domain: 'shop.example', proven: true)
      ..update(AppUpdate.chats);
    await tester.pumpAndSettle();
    for (final chat in ['Closed', 'Shop']) {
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
      // It has no ear to stay near to, and one camera.
      expect(find.text('Speaker'), findsNothing);
      await change(
        tester,
        tacita,
        CallPhase.talking,
        outgoing: false,
        films: true,
        sees: true,
      );
      await tap(tester, button('Camera'));
      expect(find.text('Turn'), findsNothing);
      // The window can have any shape.
      await system.video.show(tester, 'seen', const Size(640, 480));
      await settle(tester);
      final picture = tester.widget<VideoFrame>(find.byType(VideoFrame));
      expect(picture.fit, BoxFit.contain);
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
    await change(
      tester,
      tacita,
      CallPhase.talking,
      weak: true,
      films: true,
      sees: true,
    );
    await tap(tester, button('Camera'));
    await system.video.show(tester, 'seen', const Size(480, 640));
    await system.video.show(tester, 'filmed', const Size(480, 640));
    expect(tester.takeException(), isNull);
    await change(tester, tacita, CallPhase.hungUp, talked: 4001);
    await tester.pump(const Duration(seconds: 3));
  });
}
