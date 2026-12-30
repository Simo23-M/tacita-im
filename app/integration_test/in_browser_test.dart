// The device whose chats a real browser shows. The other half is in_browser.js, and
// .github/in-browser.sh runs both.

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/rust/api.dart';
import 'package:tacita/src/rust/frb_generated.dart';
import 'package:tacita/src/system.dart';

const relay = String.fromEnvironment('RELAY');

/// Where the two halves leave messages for each other.
const meeting = String.fromEnvironment('MEETING');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('a browser shows the chats of this device', (tester) async {
    await RustLib.init();
    final folder = await Directory.systemTemp.createTemp('tacita');
    addTearDown(() => folder.delete(recursive: true));
    Future<Tacita> open(String name) => Tacita.open(
      path: '${folder.path}/$name.db',
      key: List.filled(32, name.length),
    );
    Future<void> until(String what, Future<bool> Function() check) async {
      final end = DateTime.now().add(const Duration(seconds: 60));
      while (!await check()) {
        if (DateTime.now().isAfter(end)) fail('never: $what');
        await tester.pump(const Duration(milliseconds: 100));
      }
    }

    Future<void> tap(Finder finder) async {
      await until('$finder', () async => finder.evaluate().isNotEmpty);
      await tester.pumpAndSettle();
      await tester.ensureVisible(finder);
      await tester.tap(finder);
      await tester.pumpAndSettle();
    }

    final note = File('$meeting/said');
    Future<String> heard(String name) async {
      final file = File('$meeting/$name');
      await until(name, file.exists);
      return file.readAsString();
    }

    // They have met already. What the page shows comes from the usual kinds of file.
    final alice = await open('alice');
    final bob = await open('bob');
    final invited = await alice.invite(
      name: '',
      yourName: 'Alice',
      relay: relay,
    );
    final chat = await bob.accept(
      yourName: 'Bob',
      invite: (await alice.inviteText(chat: invited))!,
    );
    await bob.send(chat: chat, mentions: const [], text: 'hello from Bob');
    final photo = File('../media/tests/samples/halves.heic').readAsBytesSync();
    await bob.sendFile(
      chat: chat,
      draft: await bob.prepare(data: photo, purpose: PictureUse.photo),
      caption: 'the sea',
    );
    await bob.sendFile(
      chat: chat,
      draft: await bob.prepareVoice(
        data: File('../media/tests/samples/voice.ogg').readAsBytesSync(),
        levels: [10, 200],
        duration: 1000,
      ),
      caption: '',
    );
    final film = File('../media/tests/samples/video.mp4').readAsBytesSync();
    final (moment, duration) = await System().player.probe(film);
    await bob.sendFile(
      chat: chat,
      draft: await bob.prepareVideo(
        data: film,
        note: false,
        moment: moment,
        duration: duration.inMilliseconds,
      ),
      caption: 'the film',
    );
    await bob.sendFile(
      chat: chat,
      draft: await bob.prepare(data: photo, purpose: PictureUse.photo),
      caption: '',
      once: 0,
    );
    await until('the messages', () async {
      return (await alice.messages(chat: invited, limit: 9)).length == 5;
    });

    await tester.pumpWidget(TacitaApp(open: () async => alice, system: null));
    await tap(find.byIcon(Icons.more_vert));
    await tap(find.text('Use in a browser'));
    await tester.enterText(find.byType(TextField), await heard('code'));
    await tap(find.text('Connect'));
    await tap(find.text('Connect').last);
    await until(
      'the page',
      () async => find.text('Connected').evaluate().isNotEmpty,
    );

    // What is written there leaves from here.
    await until('the message of the page', () async {
      final messages = await bob.messages(chat: chat, limit: 9);
      return messages.first.text == 'written in the page';
    });
    await bob.send(chat: chat, mentions: const [], text: 'I read you');
    // The page has loaded a picture, sent another and seen the answer.
    await until('the photo of the page', () async {
      final messages = await bob.messages(chat: chat, limit: 9);
      // With all its pixels.
      return messages.any((it) => !it.outgoing && it.file?.width == 3000);
    });
    await until('the message after the fall', () async {
      final messages = await bob.messages(chat: chat, limit: 9);
      return messages.first.text == 'after the fall';
    });
    await bob.send(chat: chat, mentions: const [], text: 'I read this too');
    await heard('done');
    await tap(find.text('Disconnect'));
    await until(
      'the end',
      () async => find.text('Connect').evaluate().isNotEmpty,
    );
    await note.writeAsString('disconnected');
    await heard('closed');
  });
}
