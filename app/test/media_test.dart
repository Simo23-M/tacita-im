import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/file_view.dart';
import 'package:tacita/src/media_image.dart';
import 'package:tacita/src/rust/api.dart';
import 'package:tacita/src/screens/send_file.dart';
import 'package:tacita/src/screens/viewer.dart';

import 'fake.dart';
import 'fake_system.dart';

/// Pictures and stickers, sent and received.
void main() {
  late FakeSystem system;
  setUp(() => system = FakeSystem());

  /// Not until it settles: something may be turning without end.
  Future<void> settle(WidgetTester tester) async {
    for (var frame = 0; frame < 5; frame++) {
      await tester.pump(const Duration(milliseconds: 300));
    }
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
    await tester.tap(find.text('Bob'));
    await settle(tester);
    return tacita;
  }

  Future<void> tap(WidgetTester tester, Finder finder) async {
    await tester.tap(finder);
    await settle(tester);
  }

  Future<void> choose(WidgetTester tester, String what) async {
    await tap(tester, find.byTooltip('Attach'));
    await tap(tester, find.text(what));
  }

  testWidgets('a photo is shown before being sent with a caption', (
    tester,
  ) async {
    system.picture = Uint8List.fromList([1, 2]);
    final tacita = await open(tester);
    await choose(tester, 'Photo, GIF or video');
    expect(find.textContaining('Without place, date or device'), findsOne);
    expect(tacita.sentFiles, isEmpty);
    await tester.enterText(find.byType(TextField), 'Look');
    await tap(tester, find.byTooltip('Send'));
    final (draft, caption) = tacita.sentFiles.single;
    expect((draft.kind, caption), (FileKind.photo, 'Look'));
    // Back in the chat, where it is leaving.
    expect(find.byTooltip('Attach'), findsOne);
    expect(find.text('Look'), findsOne);
    expect(find.bySemanticsLabel(RegExp('Sending')), findsOne);
  });

  testWidgets('a large photo can be sent whole', (tester) async {
    system.picture = Uint8List.fromList('large'.codeUnits);
    final tacita = await open(tester);
    await choose(tester, 'Photo, GIF or video');
    expect(find.textContaining('200 × 100'), findsOne);
    // If it cannot be done the smaller one is still there.
    tacita.failure = Problem.fileTooLarge;
    await tap(tester, find.text('Full resolution'));
    expect(find.text('This file is too large.'), findsOne);
    tacita.failure = null;
    await tap(tester, find.text('Full resolution'));
    expect(find.textContaining('4000 × 2000'), findsOne);
    await tap(tester, find.text('Smaller'));
    expect(find.textContaining('200 × 100'), findsOne);
    await tap(tester, find.text('Full resolution'));
    await tap(tester, find.byTooltip('Send'));
    expect(tacita.sentFiles.single.$1.width, 4000);
  });

  testWidgets('nothing leaves while the whole photo is being made', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(360, 780);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita()..add('Bob', ChatState.ready);
    final whole = Completer<Draft>();
    final data = 'large'.codeUnits;
    final draft = await tacita.prepare(data: data, purpose: PictureUse.photo);
    await tester.pumpWidget(
      TacitaApp(open: () async => tacita, system: system.attach(tester)),
    );
    await settle(tester);
    unawaited(
      Navigator.of(tester.element(find.text('Bob'))).push(
        MaterialPageRoute<void>(
          builder: (_) => SendFileScreen(
            chat: 'Bob',
            draft: draft,
            whole: () => whole.future,
          ),
        ),
      ),
    );
    await settle(tester);
    await tap(tester, find.text('Full resolution'));
    expect(find.textContaining('Preparing'), findsOne);
    await tap(tester, find.byTooltip('Send'));
    expect(tacita.sentFiles, isEmpty);
    // It may finish after the screen is closed.
    await tap(tester, find.byType(BackButton).last);
    whole.complete(draft);
    await settle(tester);
    expect(tester.takeException(), isNull);
  });

  testWidgets('a small photo leaves nothing to choose', (tester) async {
    system.picture = Uint8List.fromList([1]);
    await open(tester);
    await choose(tester, 'Photo, GIF or video');
    expect(find.text('Full resolution'), findsNothing);
  });

  testWidgets('choosing nothing, or nothing good, sends nothing', (
    tester,
  ) async {
    final tacita = await open(tester);
    await choose(tester, 'Photo, GIF or video');
    expect(find.byTooltip('Attach'), findsOne);
    system.picture = Uint8List(0);
    await tester.runAsync(() async {
      await tester.tap(find.byTooltip('Attach'));
      await tester.pump();
      await tester.tap(find.text('Photo, GIF or video'));
      // The engine is asked too, and it answers when it likes.
      await Future<void>.delayed(const Duration(milliseconds: 200));
    });
    await tester.pumpAndSettle();
    expect(find.textContaining('cannot be read'), findsOne);
    system.failure = 'too-large';
    await choose(tester, 'Photo, GIF or video');
    expect(find.text('This file is too large.'), findsOne);
    expect(tacita.sentFiles, isEmpty);
  });

  testWidgets('a photo that cannot leave is not lost', (tester) async {
    system.picture = Uint8List.fromList([1]);
    final tacita = await open(tester);
    await choose(tester, 'Photo, GIF or video');
    await tester.enterText(find.byType(TextField), 'Look');
    tacita.failure = Problem.oldRelay;
    await tap(tester, find.byTooltip('Send'));
    expect(find.textContaining('This relay is too old'), findsOne);
    expect(find.text('Look'), findsOne);
    tacita.failure = null;
    await tap(tester, find.byTooltip('Send'));
    expect(tacita.sentFiles, hasLength(1));
  });

  testWidgets('a GIF from the keyboard can be sent', (tester) async {
    final tacita = await open(tester);
    final field = tester.widget<TextField>(find.byType(TextField));
    field.contentInsertionConfiguration!.onContentInserted(
      KeyboardInsertedContent(
        mimeType: 'image/gif',
        uri: 'content://keyboard/1',
        data: Uint8List.fromList('moves'.codeUnits),
      ),
    );
    await settle(tester);
    await tap(tester, find.byTooltip('Send'));
    expect(tacita.sentFiles.single.$1.kind, FileKind.animation);
  });

  testWidgets('a picture opens and can be saved', (tester) async {
    await open(tester, [fileMessage(FileKind.photo, caption: 'The sea')]);
    expect(find.text('The sea'), findsOne);
    await tap(tester, find.byType(FileView));
    expect(find.byType(ViewerScreen), findsOne);
    system.saves = false;
    await tap(tester, find.byTooltip('Save'));
    expect(find.textContaining('Saved'), findsNothing);
    system.saves = true;
    await tap(tester, find.byTooltip('Save'));
    expect(find.textContaining('Saved'), findsOne);
    expect(system.saved.keys.single, matches(r'^tacita-\d{8}-\d{6}\.jpg$'));
    expect(system.saved.values.single, [7]);
  });

  testWidgets('large and lost files are fetched on request', (tester) async {
    final tacita = await open(tester, [
      fileMessage(FileKind.photo, state: FileState.gone, message: 8),
      fileMessage(
        FileKind.photo,
        state: FileState.offered,
        size: 12 * 1024 * 1024,
      ),
    ]);
    await tap(tester, find.text('12 MB'));
    await tap(tester, find.text('No longer on the relay'));
    expect(tacita.fetched, [7, 8]);
    expect(find.byType(ViewerScreen), findsNothing);
  });

  testWidgets('what is arriving shows how far it is', (tester) async {
    await open(tester, [
      fileMessage(FileKind.photo, state: FileState.fetching),
    ]);
    final wheel = tester.widget<CircularProgressIndicator>(
      find.byType(CircularProgressIndicator),
    );
    expect(wheel.value, 0.5);
    await tap(tester, find.byType(FileView));
    expect(find.byType(ViewerScreen), findsNothing);
  });

  testWidgets('a received sticker can be kept, sent and removed', (
    tester,
  ) async {
    final tacita = await open(tester, [fileMessage(FileKind.sticker)]);
    await tap(tester, find.byType(FileView));
    await tap(tester, find.text('Keep'));
    expect(tacita.stickerList, hasLength(1));
    expect(find.text('Added to your stickers'), findsOne);

    await choose(tester, 'Sticker');
    final kept = find.descendant(
      of: find.byType(SliverGrid),
      matching: find.byType(Image),
    );
    await tap(tester, kept);
    expect(tacita.sentFiles.single.$1.kind, FileKind.sticker);

    await choose(tester, 'Sticker');
    await tester.longPress(kept);
    await settle(tester);
    await tap(tester, find.text('Remove'));
    expect(tacita.stickerList, isEmpty);
    expect(find.textContaining('No stickers yet'), findsOne);
  });

  testWidgets('a sticker is made from a picture', (tester) async {
    system.picture = Uint8List.fromList([1]);
    final tacita = await open(tester);
    await choose(tester, 'Sticker');
    system.failure = 'too-large';
    await tap(tester, find.byTooltip('New sticker'));
    expect(find.text('This file is too large.'), findsOne);
    system.failure = null;
    await tap(tester, find.byTooltip('New sticker'));
    expect(tacita.stickerList, hasLength(1));
    expect(find.textContaining('Hold one to remove it'), findsOne);
  });

  testWidgets('what only the system can read becomes what was asked', (
    tester,
  ) async {
    final tacita = _Limited();
    await tester.runAsync(() async {
      for (final (purpose, kind) in [
        (PictureUse.sticker, FileKind.sticker),
        (PictureUse.photo, FileKind.photo),
        (PictureUse.fullPhoto, FileKind.photo),
      ]) {
        final draft = await prepare(tacita, _bitmap, purpose: purpose);
        expect(draft.kind, kind);
        expect(draft.data, [255, 0, 0, 255]);
      }
      // Nobody can read this one.
      final nothing = Uint8List.fromList([1, 2, 3]);
      await expectLater(prepare(tacita, nothing), throwsA(Problem.badPicture));
    });
  });

  testWidgets('the list of chats says what arrived', (tester) async {
    await open(tester, [fileMessage(FileKind.photo)]);
    await tap(tester, find.byType(BackButton));
    expect(find.text('Photo'), findsOne);
  });

  testWidgets('what moves goes on until it is hidden', (tester) async {
    final tacita = FakeTacita();
    final draft = await tacita.prepare(
      data: 'moves'.codeUnits,
      purpose: PictureUse.photo,
    );
    final image = Image(image: MediaImage.draft(tacita, draft, side: 9));
    await tester.pumpWidget(MaterialApp(home: image));
    for (var frame = 0; frame < 5; frame++) {
      await tester.runAsync(
        () => Future<void>.delayed(const Duration(milliseconds: 20)),
      );
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(tester.widget<RawImage>(find.byType(RawImage)).image, isNotNull);
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox());
  });

  test('a picture is drawn with its proportions, within reason', () {
    Size size(int width, int height, [double available = 1000]) =>
        FileView.sizeOf(
          fileMessage(FileKind.photo, width: width, height: height).file!,
          available,
        );
    expect(size(200, 100), const Size(280, 140));
    expect(size(100, 200), const Size(140, 280));
    expect(size(200, 100, 100), const Size(100, 50));
    expect(size(5000, 1), const Size(280, 112));
    expect(size(1, 5000), const Size(112, 280));
  });
}

/// Knows no format.
class _Limited extends FakeTacita {
  @override
  Future<Draft> prepare({
    required List<int> data,
    required PictureUse purpose,
  }) async => throw Problem.badPicture;

  @override
  Future<Draft> preparePixels({
    required int width,
    required int height,
    required List<int> pixels,
    required PictureUse purpose,
  }) {
    expect((width, height), (1, 1));
    return super.prepare(data: pixels, purpose: purpose);
  }
}

/// A red point, in the format of Windows.
final _bitmap = Uint8List.fromList([
  ...'BM'.codeUnits, 58, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0, //
  40, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 24, 0, ...List.filled(24, 0), //
  0, 0, 255, 0,
]);
