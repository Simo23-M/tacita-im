import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/file_view.dart';
import 'package:tacita/src/playback.dart';
import 'package:tacita/src/recorder.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_system.dart';

/// Voices and videos, sent and received.
void main() {
  late FakeSystem system;
  late FakeMedia media;
  setUp(() {
    system = FakeSystem();
    media = system.media;
  });

  /// Not until it settles: something may be turning without end.
  Future<void> settle(WidgetTester tester) async {
    for (var frame = 0; frame < 5; frame++) {
      await tester.pump(const Duration(milliseconds: 300));
    }
  }

  Future<void> tap(WidgetTester tester, Finder finder) async {
    await tester.tap(finder);
    await settle(tester);
  }

  Future<FakeTacita> open(
    WidgetTester tester, [
    List<ChatMessage> messages = const [],
  ]) async {
    tester.view.physicalSize = const Size(360, 780);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita()..add('Bob', ChatState.ready, messages);
    await tester.pumpWidget(
      TacitaApp(open: () async => tacita.opened, system: system.attach(tester)),
    );
    await tester.pumpAndSettle();
    await tap(tester, find.text('Bob'));
    return tacita;
  }

  Future<void> chooseVideo(WidgetTester tester) async {
    await tap(tester, find.byTooltip('Attach'));
    await tap(tester, find.text('Photo, GIF or video'));
  }

  testWidgets('a voice is recorded and sent', (tester) async {
    final tacita = await open(tester);
    await tap(tester, find.byTooltip('Record a voice message'));
    expect(find.byType(TextField), findsNothing);
    for (final strength in [0.0, 1.0, 0.1]) {
      await media.level(tester, strength);
    }
    await tap(tester, find.byTooltip('Send'));
    final (draft, _) = tacita.sentFiles.single;
    expect((draft.kind, draft.duration), (FileKind.voice, 300));
    // As the ear perceives them.
    expect(draft.preview, [0, 255, 153]);
    expect(find.byType(TextField), findsOne);
    expect(find.byType(VoiceView), findsOne);
  }, skip: inBrowser);

  testWidgets('a voice can be discarded, or not begin', (tester) async {
    final tacita = await open(tester);
    await tap(tester, find.byTooltip('Record a voice message'));
    await media.level(tester, 1);
    await tap(tester, find.byTooltip('Discard'));
    expect(media.recording, isFalse);
    // Sent before anything is heard.
    await tap(tester, find.byTooltip('Record a voice message'));
    await tap(tester, find.byTooltip('Send'));
    media.microphone = false;
    await tap(tester, find.byTooltip('Record a voice message'));
    expect(find.textContaining('cannot use the microphone'), findsOne);
    expect(find.byType(TextField), findsOne);
    expect(tacita.sentFiles, isEmpty);
  });

  testWidgets('with something written there is a button to send it', (
    tester,
  ) async {
    await open(tester);
    expect(find.byTooltip('Send'), findsNothing);
    await tester.enterText(find.byType(TextField), 'Hi');
    await settle(tester);
    expect(find.byTooltip('Record a voice message'), findsNothing);
    expect(find.byTooltip('Send'), findsOne);
  });

  testWidgets('leaving the chat ends what is recorded or heard', (
    tester,
  ) async {
    final tacita = await open(tester, [fileMessage(FileKind.voice)]);
    await tap(tester, find.byTooltip('Play'));
    expect(media.playing, isNotNull);
    await tap(tester, find.byTooltip('Record a voice message'));
    expect(media.playing, isNull);
    await tap(tester, find.byType(BackButton));
    expect(media.recording, isFalse);
    await tap(tester, find.text('Bob'));
    await tap(tester, find.byTooltip('Play'));
    await tap(tester, find.byType(BackButton));
    expect(media.playing, isNull);
    expect(tacita.sentFiles, isEmpty);
  });

  testWidgets('one voice at a time, with pauses', (tester) async {
    await open(tester, [
      fileMessage(FileKind.voice, message: 1),
      fileMessage(FileKind.voice, message: 2),
    ]);
    expect(media.playing, isNull);
    await tap(tester, find.byTooltip('Play').first);
    final first = media.playing;
    await media.position(tester, 2000);
    await settle(tester);
    expect(find.text('0:02'), findsOne);
    await tap(tester, find.byTooltip('Pause'));
    expect(media.paused, isTrue);
    await tap(tester, find.byTooltip('Play').first);
    expect(media.paused, isFalse);
    // In the middle of the bars.
    await tap(tester, find.byType(Bars).first);
    expect(media.soughtTo, closeTo(2000, 100));

    // The other one is not playing: there is nowhere to go in it.
    media.soughtTo = null;
    await tap(tester, find.byType(Bars).last);
    expect(media.soughtTo, isNull);

    await tap(tester, find.byTooltip('Play'));
    expect(media.playing, isNot(first));
    // From its start, and not from where the other was.
    expect(find.text('0:02'), findsNothing);
    expect(find.byTooltip('Pause'), findsOne);
    await media.end(tester);
    await settle(tester);
    expect(find.byTooltip('Pause'), findsNothing);
  });

  testWidgets('what cannot be played says so', (tester) async {
    await open(tester, [fileMessage(FileKind.voice)]);
    media.readable = false;
    await tap(tester, find.byTooltip('Play'));
    expect(find.textContaining('cannot play it'), findsOne);
    expect(find.byTooltip('Play'), findsOne);
  });

  testWidgets('a voice that has not arrived is asked for', (tester) async {
    final tacita = await open(tester, [
      fileMessage(FileKind.voice, state: FileState.fetching, message: 1),
      fileMessage(FileKind.voice, state: FileState.offered, message: 2),
      fileMessage(FileKind.voice, state: FileState.gone, message: 3),
    ]);
    await tap(tester, find.byTooltip('Download'));
    await tap(tester, find.byTooltip('No longer on the relay'));
    expect(tacita.fetched, [2, 3]);
    expect(find.byTooltip('Play'), findsNothing);
  });

  testWidgets('a video is seen before being sent', (tester) async {
    system.picture = Uint8List.fromList('video'.codeUnits);
    final tacita = await open(tester);
    await chooseVideo(tester);
    expect(system.askedForVideo, isTrue);
    await tap(tester, find.byTooltip('Play'));
    expect(media.playing, 'video'.codeUnits);
    expect(find.byType(Texture), findsOne);
    await tester.enterText(find.byType(TextField), 'Look');
    await tap(tester, find.byTooltip('Send'));
    final (draft, caption) = tacita.sentFiles.single;
    expect((draft.kind, caption), (FileKind.video, 'Look'));
    expect((draft.width, draft.height, draft.duration), (90, 160, 4000));
    expect(media.playing, isNull);
  }, skip: inBrowser);

  testWidgets('a video that cannot be sent says so', (tester) async {
    final tacita = await open(tester);
    system.failure = 'bad-video';
    await chooseVideo(tester);
    expect(find.textContaining('This video cannot be sent'), findsOne);
    system.failure = null;
    // The system cannot read it, and then the core finds something else in it.
    system.picture = Uint8List.fromList('video'.codeUnits);
    media.readable = false;
    await chooseVideo(tester);
    expect(find.textContaining('This video cannot be sent'), findsOne);
    media.readable = true;
    system.picture = Uint8List.fromList('v'.codeUnits);
    await chooseVideo(tester);
    expect(find.textContaining('This video cannot be sent'), findsOne);
    expect(tacita.sentFiles, isEmpty);
  }, skip: inBrowser);

  testWidgets('a video plays on its own screen', (tester) async {
    await open(tester, [fileMessage(FileKind.video)]);
    // Nothing starts by itself.
    expect(media.playing, isNull);
    await tap(tester, find.byType(FileView));
    expect(media.playing, [7]);
    expect(tester.widget<RotatedBox>(find.byType(RotatedBox)).quarterTurns, 1);
    await media.position(tester, 3000);
    await settle(tester);
    expect(find.text('0:03'), findsOne);
    await tester.drag(find.byType(Slider), const Offset(-400, 0));
    expect(media.soughtTo, 0);
    // Nobody is looking any more.
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    await settle(tester);
    expect(media.paused, isTrue);
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    await settle(tester);
    await tap(tester, find.byType(BackButton));
    expect(media.playing, isNull);
  });

  testWidgets('a video note plays where it is', (tester) async {
    await open(tester, [fileMessage(FileKind.videoNote)]);
    await tap(tester, find.byType(FileView));
    expect(find.byType(Texture), findsOne);
    expect(find.byType(BackButton), findsOne);
    await tap(tester, find.byType(FileView));
    expect(media.paused, isTrue);
    await media.end(tester);
    await settle(tester);
    expect(find.byType(Texture), findsNothing);
  });

  testWidgets('a recording cannot go on without end', (tester) async {
    final tacita = await open(tester);
    await tap(tester, find.byTooltip('Record a voice message'));
    final most = Recorder.longest.inMilliseconds ~/ 100;
    for (var level = 1; level < most; level++) {
      await media.level(tester, 1);
    }
    await settle(tester);
    expect(tacita.sentFiles, isEmpty);
    await media.level(tester, 1);
    await settle(tester);
    expect(tacita.sentFiles.single.$1.duration, 15 * 60 * 1000);
  }, skip: inBrowser);

  testWidgets('what is asked while a file is being read counts', (
    tester,
  ) async {
    final player = system.attach(tester).player;
    final slow = Completer<Uint8List>();
    final first = player.play(1, () => slow.future);
    await player.play(2, () async => Uint8List(2));
    slow.complete(Uint8List(1));
    await first;
    expect((player.playing, media.playing!.length), (2, 2));

    final late = Completer<Uint8List>();
    final paused = player.play(3, () => late.future);
    await tester.pump();
    await player.pause();
    late.complete(Uint8List(3));
    await paused;
    expect((media.playing!.length, media.paused), (3, true));
  });

  testWidgets('a level that arrives late is ignored', (tester) async {
    final recorder = system.attach(tester).recorder;
    await recorder.start();
    await media.level(tester, 1);
    await recorder.finish();
    await media.level(tester, 1);
    expect(recorder.levels, hasLength(1));
  });

  test('time is easy to read', () {
    expect(describeDuration(const Duration(milliseconds: 900)), '0:00');
    expect(describeDuration(const Duration(seconds: 61)), '1:01');
    expect(describeDuration(const Duration(minutes: 75)), '75:00');
  });
}
