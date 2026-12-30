// The first time that people open the app: they register on the global relay, find each
// other there and write. The real core and a real relay. See ../README.md.

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/rust/api.dart';
import 'package:tacita/src/rust/frb_generated.dart';
import 'package:tacita/src/screens/recovery.dart';
import 'package:tacita/src/system.dart';

const relay = String.fromEnvironment('RELAY');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('people register and find each other', (tester) async {
    expect(relay, isNotEmpty, reason: 'pass --dart-define=RELAY=<address>');
    await RustLib.init();
    final folder = await Directory.systemTemp.createTemp('tacita');
    addTearDown(() => folder.delete(recursive: true));
    Future<Tacita> open(String name) => Tacita.open(
      path: '${folder.path}/$name.db',
      key: List.filled(32, name.length),
      global: relay,
    );
    Future<void> until(String what, Future<bool> Function() done) async {
      final end = DateTime.now().add(const Duration(seconds: 30));
      while (!await done()) {
        if (DateTime.now().isAfter(end)) fail('never happened: $what');
        await tester.pump(const Duration(milliseconds: 50));
      }
    }

    Future<void> see(Finder finder) async {
      await until('$finder', () async => finder.evaluate().isNotEmpty);
      await tester.pumpAndSettle();
    }

    Future<void> tap(Finder finder) async {
      await see(finder);
      await tester.ensureVisible(finder);
      await tester.pumpAndSettle();
      await tester.tap(finder);
      await tester.pump();
    }

    // Bob is there already. The relay may know these nicknames from another trial.
    final bob = await open('bob');
    expect(await bob.user(), UserState.missing);
    final last = '${DateTime.now().millisecondsSinceEpoch}';
    await bob.setProfileName(name: 'Bob');
    await bob.takeNickname(name: 'bob_$last', relay: '');
    expect(await bob.user(), UserState.registered);

    late Tacita ann;
    await tester.pumpWidget(
      TacitaApp(open: () async => ann = await open('ann'), system: System()),
    );
    final create = find.byType(FilledButton);
    await see(create);
    Future<void> fill(String nickname) async {
      final fields = find.byType(TextField);
      await tester.enterText(fields.first, 'Ann');
      await tester.enterText(fields.last, nickname);
      await tester.pumpAndSettle();
    }

    // His nickname is taken, and she is still nobody.
    await fill('Bob_$last');
    await tap(create);
    await until(
      'the refusal',
      () async => tester.widget<FilledButton>(create).onPressed != null,
    );
    expect(await ann.user(), UserState.missing);
    await fill('ann_$last');
    await tap(create);
    await until(
      'the user',
      () async => await ann.user() == UserState.registered,
    );
    // She looks for him and writes.
    // The recovery key has a trial of its own.
    await tap(
      find.descendant(
        of: find.byType(RecoveryKeyScreen),
        matching: find.byType(OutlinedButton),
      ),
    );
    await tap(find.byIcon(Icons.search));
    await see(find.byType(TextField));
    await tester.enterText(find.byType(TextField), 'bob_$last');
    await see(find.byIcon(Icons.person_search_outlined));
    await tester.tap(find.byIcon(Icons.person_search_outlined));
    await see(find.text('global'));
    await tap(find.byType(TextButton));
    await see(find.byType(FilledButton));
    await tester.enterText(find.byType(TextField).first, 'ciao Bob');
    await tester.pumpAndSettle();
    await tap(find.byType(FilledButton));
    await until('the request', () async => (await bob.requests()).isNotEmpty);
    final request = (await bob.requests()).single;
    expect((request.name, request.text), ('Ann', 'ciao Bob'));
    await bob.acceptRequest(id: request.id, yourName: 'Bob');
    await until(
      'the chat',
      () async => (await ann.chats()).single.state == ChatState.ready,
    );

    // Another device of Bob is not another user.
    final pc = await open('pc');
    final code = await bob.deviceCode(relay: relay);
    await pc.linkTo(code: code.text, name: 'PC');
    await until('the device', () async => (await bob.newDevices()).isNotEmpty);
    await bob.approveDevice(
      id: (await bob.newDevices()).single.id,
      thisName: 'Phone',
    );
    await until(
      'the nickname there',
      () async => (await pc.nickname()).name == 'bob_$last',
    );
    expect(await pc.user(), UserState.registered);

    // Whoever deletes their user is found no more, and the nickname is free.
    await ann.dropNickname();
    expect(await ann.user(), UserState.missing);
    await until('the nickname free', () async {
      final found = await bob.search(name: 'ann_$last');
      return found.found.isEmpty && found.silent.isEmpty;
    });
  });
}
