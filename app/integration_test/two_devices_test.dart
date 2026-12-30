// A new device enters the account of another, with the real core and a real relay. See
// ../README.md.

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/rust/api.dart';
import 'package:tacita/src/rust/frb_generated.dart';
import 'package:tacita/src/system.dart';

const relay = String.fromEnvironment('RELAY');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('a person uses two devices', (tester) async {
    expect(relay, isNotEmpty, reason: 'pass --dart-define=RELAY=<address>');
    await RustLib.init();
    final folder = await Directory.systemTemp.createTemp('tacita');
    addTearDown(() => folder.delete(recursive: true));
    String path(String name) => '${folder.path}/$name.db';
    Future<Tacita> open(String name) =>
        Tacita.open(path: path(name), key: List.filled(32, name.length));
    Future<void> waitUntil(Future<bool> Function() done, String what) async {
      final end = DateTime.now().add(const Duration(seconds: 20));
      while (!await done()) {
        if (DateTime.now().isAfter(end)) fail('never happened: $what');
        await tester.pump(const Duration(milliseconds: 50));
      }
    }

    Future<void> waitFor(Finder finder) async {
      await waitUntil(() async => finder.evaluate().isNotEmpty, '$finder');
      await tester.pumpAndSettle();
    }

    Future<List<String>> texts(Tacita of, String chat) async => [
      for (final message in await of.messages(chat: chat, limit: 20))
        if (message.event == null) message.text,
    ];

    // Alice has talked with Bob on her phone.
    final phone = await open('phone');
    final bob = await open('bob');
    await phone.setProfileName(name: 'Alice');
    final invited = await phone.invite(
      name: 'Bob',
      yourName: 'Alice',
      relay: relay,
    );
    final withAlice = await bob.accept(
      yourName: 'Bob',
      invite: (await phone.inviteText(chat: invited))!,
    );
    await phone.send(
      chat: invited,
      mentions: const [],
      text: 'ciao dal telefono',
    );
    await waitUntil(
      () async => (await texts(bob, withAlice)).isNotEmpty,
      'the first message',
    );

    // The app is on her computer.
    var erased = 0;
    await tester.pumpWidget(
      TacitaApp(
        open: () => open('computer'),
        erase: () async {
          erased++;
          await File(path('computer')).delete();
        },
        system: System(),
      ),
    );
    await waitFor(find.byType(TextButton));
    await tester.tap(find.byType(TextButton).first);
    await tester.pumpAndSettle();
    final code = await phone.deviceCode(relay: relay);
    expect((await bob.readCode(text: code.text)).kind, CodeKind.device);
    await tester.enterText(find.byType(TextField).last, code.text);
    await tester.pump();
    await tester.ensureVisible(find.byType(FilledButton));
    await tester.tap(find.byType(FilledButton));
    await waitUntil(
      () async => (await phone.newDevices()).isNotEmpty,
      'the computer asks',
    );
    final device = (await phone.newDevices()).single;
    await waitFor(find.text(device.digits));
    await phone.approveDevice(id: device.id, thisName: 'Telefono');

    // What was said is there, and both people reach all the devices.
    await waitFor(find.text('Bob'));
    await phone.hideDeviceCode();
    await tester.tap(find.text('Bob'));
    await waitFor(find.text('ciao dal telefono'));
    await waitUntil(
      () async => (await bob.codes(chat: withAlice))!.devices == 2,
      'Bob knows of the computer',
    );
    await tester.enterText(find.byType(TextField), 'e dal computer');
    await tester.pump();
    await tester.tap(find.byIcon(Icons.arrow_upward));
    await waitUntil(
      () async =>
          (await texts(bob, withAlice)).contains('e dal computer') &&
          (await texts(phone, invited)).contains('e dal computer'),
      'the message from the computer',
    );
    await bob.send(
      chat: withAlice,
      mentions: const [],
      text: 'vi leggo entrambi',
    );
    await waitFor(find.text('vi leggo entrambi'));
    // Read here, read there.
    await waitUntil(() async {
      final chat = (await phone.chats()).single;
      return chat.last?.text == 'vi leggo entrambi' && chat.unread == 0;
    }, 'read on the phone too');

    // Whoever knows the nickname finds the person, from whichever device they took it.
    await phone.takeNickname(name: 'Alice_1', relay: relay);
    final seen = (await bob.search(name: '@alice_1')).found.single;
    expect((seen.own, seen.chat), (false, withAlice));
    await expectLater(
      bob.takeNickname(name: 'alice_1', relay: relay),
      throwsA(Problem.nicknameTaken),
    );
    // The list of chats is beside the chat.
    await tester.tap(find.byIcon(Icons.search));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), 'alice_1');
    await waitFor(find.byIcon(Icons.person_search_outlined));
    await tester.tap(find.byIcon(Icons.person_search_outlined));
    await waitFor(find.text('@alice_1'));

    // Removed, it forgets everything.
    final computer = (await phone.devices()).firstWhere((it) => !it.this_);
    await phone.unlinkDevice(id: computer.id);
    await waitFor(find.byType(AlertDialog));
    expect(erased, 1);
    await tester.tap(find.byType(TextButton).last);
    await tester.pumpAndSettle();
    expect(find.text('Bob'), findsNothing);
    await bob.send(
      chat: withAlice,
      mentions: const [],
      text: 'solo al telefono',
    );
    await waitUntil(
      () async => (await texts(phone, invited)).contains('solo al telefono'),
      'the phone goes on',
    );
  });
}
