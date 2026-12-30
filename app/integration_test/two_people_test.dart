// The whole app with the real core and a real relay. See ../README.md.

import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/avatar.dart';
import 'package:tacita/src/delivery.dart';
import 'package:tacita/src/file_view.dart';
import 'package:tacita/src/layout.dart';
import 'package:tacita/src/qr_view.dart';
import 'package:tacita/src/quote.dart';
import 'package:tacita/src/reactions.dart';
import 'package:tacita/src/rust/api.dart';
import 'package:tacita/src/screens/group.dart';
import 'package:tacita/src/screens/once.dart';
import 'package:tacita/src/screens/viewer.dart';
import 'package:tacita/src/rust/frb_generated.dart';
import 'package:tacita/src/system.dart';

const relay = String.fromEnvironment('RELAY');

/// What a camera would see of a code, one byte of brightness for each pixel.
(Uint8List, int) photograph(QrCode code) {
  const zoom = 4;
  final width = (code.size + 2 * code.border) * zoom;
  final picture = Uint8List(width * width)..fillRange(0, width * width, 255);
  for (var at = 0; at < picture.length; at++) {
    final x = at % width ~/ zoom - code.border;
    final y = at ~/ width ~/ zoom - code.border;
    final inside = x >= 0 && y >= 0 && x < code.size && y < code.size;
    if (inside && code.squares[y * code.size + x] == 1) picture[at] = 0;
  }
  return (picture, width);
}

/// A picture made by the engine, as large as a small photo.
Future<Uint8List> _photo({int width = 300, int height = 200}) async {
  final recorder = ui.PictureRecorder();
  final paint = Paint()..color = const Color(0xFF2060A0);
  Canvas(recorder)
      .drawRect(Rect.fromLTWH(0, 0, width * 1.0, height * 1.0), paint);
  final image = await recorder.endRecording().toImage(width, height);
  final data = await image.toByteData(format: ui.ImageByteFormat.png);
  return data!.buffer.asUint8List();
}

void main() {
  // The list beside it has a menu too.
  final inGroup = find.descendant(
    of: find.byType(GroupScreen),
    matching: find.byIcon(Icons.more_vert),
  );

  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('two people meet and talk', (tester) async {
    expect(relay, isNotEmpty, reason: 'pass --dart-define=RELAY=<address>');
    await RustLib.init();
    final folder = await Directory.systemTemp.createTemp('tacita');
    addTearDown(() => folder.delete(recursive: true));
    Future<Tacita> open(String name) => Tacita.open(
      path: '${folder.path}/$name.db',
      key: List.filled(32, name.length),
    );
    Future<void> waitFor(Finder finder) async {
      final end = DateTime.now().add(const Duration(seconds: 20));
      while (finder.evaluate().isEmpty) {
        if (DateTime.now().isAfter(end)) fail('never appeared: $finder');
        await tester.pump(const Duration(milliseconds: 50));
      }
      await tester.pumpAndSettle();
    }

    /// Deleting takes a moment, and only then does the screen close.
    Future<void> waitUntilGone(Finder finder) async {
      final end = DateTime.now().add(const Duration(seconds: 20));
      while (finder.evaluate().isNotEmpty) {
        if (DateTime.now().isAfter(end)) fail('never went away: $finder');
        await tester.pump(const Duration(milliseconds: 50));
      }
      await tester.pumpAndSettle();
    }

    /// Without waiting for the end of movements: a call never stops counting.
    Future<void> waitForIcon(IconData icon) async {
      final end = DateTime.now().add(const Duration(seconds: 20));
      while (find.byIcon(icon).hitTestable().evaluate().isEmpty) {
        if (DateTime.now().isAfter(end)) fail('never appeared: $icon');
        await tester.pump(const Duration(milliseconds: 50));
      }
    }

    // Alice uses the app, Bob the same bridge without a screen.
    final bob = await open('bob');
    final system = System();
    await tester.pumpWidget(
      TacitaApp(open: () => open('alice'), system: system),
    );
    await waitFor(find.byType(FilledButton));
    await tester.tap(find.byType(FilledButton));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField).at(1), 'Alice');
    await tester.enterText(find.byType(TextField).last, relay);
    await tester.tap(find.byType(FilledButton));
    await waitFor(find.byType(OutlinedButton));
    await tester.ensureVisible(find.byType(OutlinedButton).last);
    await tester.tap(find.byType(OutlinedButton).last);
    await tester.pumpAndSettle();
    final invite = (await Clipboard.getData('text/plain'))!.text!;

    // What the screen shows is what a camera reads.
    final painted = find.descendant(
      of: find.byType(QrView),
      matching: find.byType(RepaintBoundary),
    );
    final boundary = tester.renderObject<RenderRepaintBoundary>(painted);
    final image = await boundary.toImage(pixelRatio: 2);
    final pixels = (await image.toByteData())!;
    final scanned = await bob.scan(
      luma: [
        for (var i = 0; i < pixels.lengthInBytes; i += 4) pixels.getUint8(i),
      ],
      width: image.width,
      height: image.height,
      stride: image.width,
    );
    expect(scanned, invite);

    // Alice writes before Bob has seen the invite.
    await tester.enterText(find.byType(TextField), 'ci sei?');
    await tester.pump();
    await tester.tap(find.byIcon(Icons.arrow_upward));
    await waitFor(find.text('ci sei?'));

    // Inside another message and broken into lines, as some chat apps do.
    final broken =
        'Ciao! ${invite.substring(0, 200)}\n${invite.substring(200)}\n';
    final info = await bob.readCode(text: broken);
    expect(relay, endsWith(info.host));
    expect(info.kind, CodeKind.invite);
    final chat = await bob.accept(yourName: 'Bob', invite: broken);
    final arrival = DateTime.now().add(const Duration(seconds: 20));
    while ((await bob.messages(chat: chat, limit: 10)).isEmpty) {
      if (DateTime.now().isAfter(arrival)) fail('the draft never arrived');
      await tester.pump(const Duration(milliseconds: 50));
    }
    expect((await bob.messages(chat: chat, limit: 10)).single.text, 'ci sei?');
    await bob.send(chat: chat, mentions: const [], text: 'ciao da Bob');

    // The invite gives way to the conversation by itself.
    await waitFor(find.text('ciao da Bob'));
    // Each side sees the name that the other gave.
    await waitFor(find.text('Bob'));
    // The button took the focus away.
    await tester.tap(find.byType(TextField));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), 'ciao da Alice');
    await waitFor(find.byIcon(Icons.arrow_upward));
    await tester.tap(find.byIcon(Icons.arrow_upward));
    await waitFor(find.text('ciao da Alice'));
    final end = DateTime.now().add(const Duration(seconds: 20));
    List<ChatMessage> messages;
    do {
      await tester.pump(const Duration(milliseconds: 50));
      messages = await bob.messages(chat: chat, limit: 10);
    } while (messages.length < 3 && DateTime.now().isBefore(end));
    expect(messages.first.text, 'ciao da Alice');
    expect(messages.first.outgoing, isFalse);
    expect((await bob.chats()).single.theirName, 'Alice');

    // Alice sees that it has reached Bob, who answers it.
    await waitFor(
      find.byWidgetPredicate(
        (it) => it is DeliveryMark && (it.message.arrived ?? false),
      ),
    );
    await bob.send(
      chat: chat,
      mentions: const [],
      text: 'rispondo',
      answers: messages.first.number,
    );
    await waitFor(find.byType(QuoteView));
    expect(
      tester.widget<QuoteView>(find.byType(QuoteView)).quote.text,
      'ciao da Alice',
    );

    // Bob reacts, sends a document and takes back a message.
    await bob.react(chat: chat, message: messages.first.number, emoji: '👍');
    await waitFor(find.byType(ReactionsView));
    await bob.sendFile(
      chat: chat,
      draft: await bob.prepareDocument(name: 'conto.pdf', data: [1, 2, 3]),
      caption: '',
    );
    await waitFor(find.text('conto.pdf'));
    await bob.send(chat: chat, mentions: const [], text: 'sbagliato');
    await waitFor(find.text('sbagliato'));
    final wrong = (await bob.messages(chat: chat, limit: 1)).single;
    await bob.deleteMessage(
      chat: chat,
      message: wrong.number,
      everywhere: true,
    );
    final gone = DateTime.now().add(const Duration(seconds: 20));
    while (find.text('sbagliato').evaluate().isNotEmpty) {
      if (DateTime.now().isAfter(gone)) fail('it was not deleted');
      await tester.pump(const Duration(milliseconds: 50));
    }

    // A photo that can be opened once, and then exists nowhere.
    final secret = File('../media/tests/samples/halves.heic');
    await bob.sendFile(
      chat: chat,
      draft: await bob.prepare(
        data: secret.readAsBytesSync(),
        purpose: PictureUse.photo,
      ),
      caption: '',
      once: 0,
    );
    await waitForIcon(Icons.timer_outlined);
    Future<bool> openPhoto() async {
      await tester.tap(find.byType(OnceView));
      await tester.pumpAndSettle();
      return find.byType(OnceScreen).evaluate().isNotEmpty;
    }

    // A small one is fetched by itself, but not at once.
    final fetched = DateTime.now().add(const Duration(seconds: 20));
    while (!await openPhoto()) {
      if (DateTime.now().isAfter(fetched)) fail('the photo never arrived');
      await tester.pump(const Duration(milliseconds: 200));
    }
    await waitFor(find.byType(InteractiveViewer));
    await tester.pageBack();
    await tester.pumpAndSettle();
    await waitForIcon(Icons.hide_image_outlined);
    expect(await openPhoto(), isFalse);

    // The face of Bob, who has a name.
    await bob.setProfilePicture(
      picture: (await bob.prepare(
        data: secret.readAsBytesSync(),
        purpose: PictureUse.profile,
      )).data,
    );
    await waitFor(
      find.byWidgetPredicate((it) => it is Avatar && it.picture != null),
    );

    // A photo goes from one to the other, and the relay keeps nothing of it.
    final draft = await bob.prepare(
      data: await _photo(),
      purpose: PictureUse.photo,
    );
    expect((draft.kind, draft.width), (FileKind.photo, 300));
    await bob.sendFile(chat: chat, draft: draft, caption: 'il mare');
    await waitFor(find.text('il mare'));
    final photo = find.byWidgetPredicate(
      (it) => it is FileView && it.file.kind == FileKind.photo,
    );
    ChatFile arrived() => tester.widget<FileView>(photo).file;
    while (arrived().state != FileState.here) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    await tester.tap(photo);
    await waitFor(find.byType(ViewerScreen));
    final shownPhoto = find.descendant(
      of: find.byType(ViewerScreen),
      matching: find.byWidgetPredicate(
        (widget) => widget is RawImage && widget.image?.width == 300,
      ),
    );
    await waitFor(shownPhoto);
    await tester.pageBack();
    await tester.pumpAndSettle();
    // One with more pixels than usual, first smaller and then whole.
    final large = await _photo(width: 3000, height: 2000);
    final smaller = await bob.prepare(data: large, purpose: PictureUse.photo);
    expect((smaller.width, smaller.reduced), (2048, true));
    final whole = await bob.prepare(data: large, purpose: PictureUse.fullPhoto);
    expect((whole.width, whole.reduced), (3000, false));
    // A sticker that Bob has made.
    await bob.addSticker(
      draft: await bob.prepare(
        data: await _photo(),
        purpose: PictureUse.sticker,
      ),
    );
    final sticker = (await bob.stickers()).single.id;
    await bob.sendSticker(chat: chat, id: sticker);
    await waitFor(
      find.byWidgetPredicate(
        (widget) =>
            widget is FileView &&
            widget.file.kind == FileKind.sticker &&
            widget.file.state == FileState.here,
      ),
    );

    // A voice and a video, which the system plays from memory.
    final samples = Directory('../media/tests/samples');
    Uint8List read(String name) =>
        File('${samples.path}/$name').readAsBytesSync();
    final voice = await bob.prepareVoice(
      data: read('voice.ogg'),
      levels: [10, 200],
      duration: 1000,
    );
    await bob.sendFile(chat: chat, draft: voice, caption: '');
    final player = system.player;
    await waitFor(find.byTooltip('Play'));
    await tester.tap(find.byTooltip('Play'));
    await waitFor(find.byTooltip('Pause'));
    while (player.duration == Duration.zero) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    expect(player.duration.inMilliseconds, closeTo(1000, 50));
    await player.stop();

    final data = read('video.mp4');
    expect(await bob.isVideo(data: data), isTrue);
    final (moment, duration) = await player.probe(data);
    expect((moment.width, moment.height), (64, 48));
    final video = await bob.prepareVideo(
      data: data,
      note: false,
      moment: moment,
      duration: duration.inMilliseconds,
    );
    await bob.sendFile(chat: chat, draft: video, caption: 'il video');
    await waitFor(find.text('il video'));
    final videoView = find.byWidgetPredicate(
      (widget) =>
          widget is FileView &&
          widget.file.kind == FileKind.video &&
          widget.file.state == FileState.here,
    );
    await waitFor(videoView);
    await tester.tap(videoView);
    await waitFor(find.byType(Texture));
    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(player.playing, isNull);

    // Both see the same two codes, the other way round.
    final codes = (await bob.codes(chat: chat))!;
    await tester.tap(find.byIcon(Icons.info_outline));
    await tester.pumpAndSettle();
    final shown = tester
        .widgetList<SelectableText>(find.byType(SelectableText))
        .map(
          (text) =>
              text.textSpan!.toPlainText().split(RegExp(r'\s+')).join(' '),
        );
    expect(shown, containsAllInOrder([codes.theirs, codes.yours]));

    // Bob's camera sees the code on Alice's screen, and his device compares.
    final compare = find.byType(OutlinedButton).first;
    await tester.dragUntilVisible(
      compare,
      find.byType(PageList),
      const Offset(0, -100),
    );
    await tester.pumpAndSettle();
    await tester.tap(compare);
    await waitFor(find.byType(QrView));
    final code = tester.widget<QrView>(find.byType(QrView)).code;
    final (picture, width) = photograph(code);
    final seen = await bob.scan(
      luma: picture,
      width: width,
      height: width,
      stride: width,
    );
    expect(await bob.compare(chat: chat, scanned: seen!), isTrue);
    expect((await bob.chats()).single.verified, isTrue);
    expect(await bob.compare(chat: chat, scanned: 'something'), isNull);
    await tester.pageBack();
    await tester.pumpAndSettle();
    final record = await bob.companyRecord(domain: 'https://shop.example/');
    expect(record.name, '_tacita.shop.example');
    expect(record.value, 'tacita=${codes.yours.replaceAll(' ', '')}');

    // Its own invite is of no use to Alice.
    await expectLater(
      bob.accept(yourName: '', invite: 'tacita://nonsense'),
      throwsA(Problem.invalidInvite),
    );

    // Alice creates a group from the screen, and Bob joins it.
    Future<T> untilBob<T>(Future<T?> Function() read) async {
      final end = DateTime.now().add(const Duration(seconds: 20));
      while (true) {
        final value = await read();
        if (value != null) return value;
        if (DateTime.now().isAfter(end)) fail('Bob waited in vain');
        await tester.pump(const Duration(milliseconds: 50));
      }
    }

    // The window is wide, so the list of chats is beside the details.
    await tester.pageBack();
    await tester.pumpAndSettle();
    // The other one, in the chat, attaches something.
    await tester.tap(find.byIcon(Icons.add).first);
    await tester.pumpAndSettle();
    await tester.tap(find.byType(OutlinedButton).last);
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField).first, 'Gita');
    await tester.tap(find.byType(CheckboxListTile));
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.byType(FilledButton));
    await tester.tap(find.byType(FilledButton));
    await waitFor(find.widgetWithText(AppBar, 'Gita'));
    final received = await untilBob(() async {
      final messages = await bob.messages(chat: chat, limit: 10);
      return messages.first.invite;
    });
    expect((received.name, received.open), ('Gita', true));
    final group = await bob.joinGroup(group: received.group, yourName: 'Bob');
    await untilBob(() async {
      final chats = (await bob.chats()).where((chat) => chat.id == group);
      return chats.single.state == ChatState.ready ? true : null;
    });
    await bob.send(chat: group, mentions: const [], text: 'ciao a tutti');
    await waitFor(find.text('ciao a tutti'));

    // He corrects it, and sends it also to Alice alone.
    final written = await bob.messages(chat: group, limit: 1);
    await bob.edit(
      chat: group,
      message: written.single.number,
      text: 'ciao gente',
    );
    await waitFor(find.text('ciao gente'));
    expect(find.text('ciao a tutti'), findsNothing);
    // She had read it, so she is told.
    await waitFor(find.byIcon(Icons.edit_outlined));
    await bob.forward(message: written.single.number, chats: [chat]);
    final found = await bob.findMessages(text: 'GENTE');
    expect(found.map((it) => it.chat), unorderedEquals([group, chat]));
    expect(found.where((it) => it.message.forwarded).single.chat, chat);

    // He asks something, and Alice answers with a touch.
    await bob.sendPoll(
      chat: group,
      question: 'dove?',
      options: ['mare', 'monti'],
      multiple: false,
    );
    await waitFor(find.text('monti'));
    await tester.tap(find.text('monti'));
    await untilBob(() async {
      final asked = await bob.messages(chat: group, limit: 1);
      final options = asked.single.poll!.options;
      return options.map((it) => it.count).join() == '01' ? true : null;
    });

    // His chats can be read again somewhere else, with the key of the copy.
    final copy = '${Directory.systemTemp.createTempSync().path}/copy';
    final key = await bob.backUp(path: copy, withFiles: true);
    final reader = await open('reader');
    await expectLater(
      reader.restore(path: copy, key: '${key.substring(1)}${key[0]}'),
      throwsA(Problem.wrongBackupKey),
    );
    expect((await reader.restore(path: copy, key: key)).chats, 2);
    final again = await reader.findMessages(text: 'gente');
    expect(again, hasLength(2));
    expect((await reader.chats()).every((it) => it.restored), isTrue);
    await tester.tap(find.byIcon(Icons.info_outline));
    await waitFor(inGroup);

    // Made an administrator from the screen, Bob can change the name.
    await tester.tap(inGroup);
    await tester.pumpAndSettle();
    await tester.tap(find.byWidgetPredicate((it) => it is PopupMenuItem).first);
    await tester.pumpAndSettle();
    await untilBob(() async {
      final info = await bob.group(group: group);
      return info.youAdmin ? true : null;
    });
    await bob.renameGroup(group: group, name: 'Mare');
    await waitFor(find.widgetWithText(AppBar, 'Mare'));

    // Bob calls the group. Alice refuses, and could still enter while he is there.
    await bob.startCall(chat: group, video: false);
    await waitForIcon(Icons.call);
    await tester.tap(find.byIcon(Icons.call_end));
    await untilBob(() async {
      final call = await bob.currentCall();
      return call?.phase == CallPhase.talking && call!.people!.isEmpty
          ? true
          : null;
    });
    final openCall = await bob.messages(chat: group, limit: 1);
    expect(openCall.single.groupCall?.over, false);
    await bob.hangUp();
    await untilBob(() async {
      final last = await bob.messages(chat: group, limit: 1);
      return last.single.groupCall!.over ? true : null;
    });
    await bob.deleteChat(chat: group);
    await untilBob(() async => inGroup.evaluate().isEmpty ? true : null);
    await tester.drag(find.byType(PageList), const Offset(0, -2000));
    await tester.pumpAndSettle();
    await tester.tap(find.byType(OutlinedButton).last);
    await tester.pumpAndSettle();
    await tester.tap(find.byType(TextButton).last);
    await tester.pumpAndSettle();
    await waitUntilGone(find.text('Mare'));
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    await tester.tap(find.byIcon(Icons.info_outline));
    await tester.pumpAndSettle();

    // Bob is told that Alice has deleted the chat.
    await tester.dragUntilVisible(
      find.byType(OutlinedButton).last,
      find.byType(PageList),
      const Offset(0, -100),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byType(OutlinedButton).last);
    await tester.pumpAndSettle();
    await tester.tap(find.byType(TextButton).last);
    await tester.pumpAndSettle();
    await waitUntilGone(find.text('Bob'));
    final limit = DateTime.now().add(const Duration(seconds: 20));
    while ((await bob.chats()).single.state != ChatState.closed) {
      if (DateTime.now().isAfter(limit)) fail('Bob was never told');
      await tester.pump(const Duration(milliseconds: 50));
    }
    await expectLater(
      bob.send(chat: chat, mentions: const [], text: 'hello?'),
      throwsA(Problem.chatClosed),
    );

    // Alice has a public id, and Carla writes to her without asking for an invite.
    await tester.tap(find.byIcon(Icons.more_vert));
    await tester.pumpAndSettle();
    await tester.tap(find.byType(MenuItemButton).first);
    // The relay in use is proposed by itself.
    await waitFor(find.text(relay.split('@').last));
    await tester.tap(find.byType(FilledButton));
    await waitFor(find.byType(QrView));
    final publicCode = tester.widget<QrView>(find.byType(QrView)).code;
    final (publicPicture, publicWidth) = photograph(publicCode);
    final carla = await open('carla');
    final id = (await carla.scan(
      luma: publicPicture,
      width: publicWidth,
      height: publicWidth,
      stride: publicWidth,
    ))!;
    expect((await carla.readCode(text: id)).kind, CodeKind.publicId);
    final asked = await carla.request(
      code: id,
      name: 'Alice',
      yourName: 'Carla',
      text: 'ti ho trovata',
    );
    expect((await carla.chats()).single.state, ChatState.asked);
    await tester.pageBack();
    await waitFor(find.byIcon(Icons.person_add_alt));
    await tester.tap(find.byIcon(Icons.person_add_alt));
    await waitFor(find.text('ti ho trovata'));
    await tester.tap(find.byType(FilledButton));
    await waitFor(find.byType(AlertDialog));
    await tester.tap(find.byType(TextButton).last);
    // The request is the first message of the chat.
    await waitFor(find.widgetWithText(AppBar, 'Carla'));
    await waitFor(find.text('ti ho trovata'));
    await tester.enterText(find.byType(TextField), 'eccomi');
    await tester.pump();
    await tester.tap(find.byIcon(Icons.arrow_upward));
    final last = DateTime.now().add(const Duration(seconds: 20));
    while ((await carla.messages(chat: asked, limit: 10)).length < 2) {
      if (DateTime.now().isAfter(last)) fail('Carla never got an answer');
      await tester.pump(const Duration(milliseconds: 50));
    }
    final talk = await carla.messages(chat: asked, limit: 10);
    expect(talk.map((it) => it.text), ['eccomi', 'ti ho trovata']);

    // They call each other. Nobody answers, because this computer may have no microphone.
    Future<void> waitForCall(CallPhase phase) async {
      final end = DateTime.now().add(const Duration(seconds: 20));
      while ((await carla.currentCall())?.phase != phase) {
        if (DateTime.now().isAfter(end)) fail('Carla never saw: $phase');
        await tester.pump(const Duration(milliseconds: 50));
      }
    }

    Future<void> tapInCall(IconData icon) async {
      await waitForIcon(icon);
      await tester.tap(find.byIcon(icon));
      await tester.pump();
    }

    await carla.startCall(chat: asked, video: false);
    // The green button is there only while it rings.
    await waitForIcon(Icons.call);
    await waitForCall(CallPhase.ringing);
    await tapInCall(Icons.call_end);
    await waitForCall(CallPhase.declined);
    await waitFor(find.byIcon(Icons.call_received));

    await tapInCall(Icons.call_outlined);
    await waitForCall(CallPhase.ringing);
    carla.hangUp();
    await waitFor(find.byIcon(Icons.call_made));
    final calls = await carla.messages(chat: asked, limit: 2);
    expect(calls.map((it) => it.call?.outcome), [
      CallOutcome.declined,
      CallOutcome.declined,
    ]);
    expect(calls.map((it) => it.outgoing), [false, true]);
    // The end stays on the screen for a moment.
    await waitFor(find.byType(TextField).hitTestable());

    carla.dispose();
    bob.dispose();
  });
}
