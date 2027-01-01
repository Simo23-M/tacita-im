// Someone chooses the global relay, registers, loses the phone and is the same person on a
// new one. The real core and a real relay. See ../README.md.

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/rust/api.dart';
import 'package:tacita/src/rust/frb_generated.dart';
import 'package:tacita/src/screens/recovery.dart';
import 'package:tacita/src/screens/relays.dart';
import 'package:tacita/src/screens/user.dart';
import 'package:tacita/src/system.dart';

const relay = String.fromEnvironment('RELAY');

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('a person comes back', (tester) async {
    expect(relay, isNotEmpty, reason: 'pass --dart-define=RELAY=<address>');
    await RustLib.init();
    final folder = await Directory.systemTemp.createTemp('tacita');
    addTearDown(() => folder.delete(recursive: true));
    Future<Tacita> open(String name) => Tacita.open(
      path: '${folder.path}/$name.db',
      key: List.filled(32, name.length),
    );
    Future<void> until(String what, Future<bool> Function() done) async {
      final end = DateTime.now().add(const Duration(seconds: 30));
      while (!await done()) {
        if (DateTime.now().isAfter(end)) {
          final shown = find.byType(Text).evaluate();
          final texts = [for (final it in shown) (it.widget as Text).data];
          fail('never happened: $what. On the screen: $texts');
        }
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

    Finder on<T extends Widget>(Type button) =>
        find.descendant(of: find.byType(T), matching: find.byType(button));

    /// Starts the app on a device, and chooses the global relay there.
    Future<Tacita> start(String name) async {
      final tacita = await open(name);
      await tester.pumpWidget(
        TacitaApp(
          key: ValueKey(name),
          open: () async => tacita,
          system: System(),
        ),
      );
      // After the one for an account on another device.
      await see(find.byType(TextButton));
      await tap(find.byType(TextButton).last);
      await see(find.byType(GlobalRelayScreen));
      await tester.enterText(on<GlobalRelayScreen>(TextField), relay);
      await tester.pumpAndSettle();
      await tap(on<GlobalRelayScreen>(FilledButton));
      await see(find.byType(CreateUserScreen));
      return tacita;
    }

    final last = '${DateTime.now().millisecondsSinceEpoch}';
    final bob = await open('bob');
    await bob.setGlobalRelay(address: relay);
    await bob.setProfileName(name: 'Bob');
    await bob.takeNickname(name: 'bob_$last', relay: '');

    final lost = await start('lost');
    final fields = on<CreateUserScreen>(TextField);
    await tester.enterText(fields.first, 'Ann');
    await tester.enterText(fields.last, 'ann_$last');
    await tester.pumpAndSettle();
    await tap(on<CreateUserScreen>(FilledButton));
    await tap(on<RecoveryKeyScreen>(FilledButton));
    final shown = on<RecoveryKeyScreen>(SelectableText);
    await see(shown);
    final key = tester.widget<SelectableText>(shown).data!;
    await tap(on<RecoveryKeyScreen>(FilledButton));
    expect(await lost.recovery(), RecoveryState.ready);
    final her = (await bob.search(name: 'ann_$last')).found.single;
    await bob.request(
      code: her.code,
      name: 'Ann',
      yourName: 'Bob',
      text: 'Hello',
    );
    await until('the request', () async => (await lost.requests()).isNotEmpty);
    await lost.acceptRequest(
      id: (await lost.requests()).single.id,
      yourName: 'Ann',
    );
    await until(
      'the chat',
      () async => (await bob.chats()).single.state == ChatState.ready,
    );

    // The new phone. The key is read badly at first.
    final found = await start('found2');
    // Those are at the bottom of the page.
    final page = on<CreateUserScreen>(Scrollable).first;
    await see(page);
    await tester.drag(page, const Offset(0, -2000));
    await tester.pumpAndSettle();
    // Above the one that changes the relay.
    final others = on<CreateUserScreen>(TextButton);
    await tap(others.at(others.evaluate().length - 2));
    await see(find.byType(RecoverScreen));
    final field = on<RecoverScreen>(TextField);
    await tester.enterText(field, key.substring(1));
    await tester.pumpAndSettle();
    await tap(on<RecoverScreen>(FilledButton));
    // The help of the field stays, and below the button there is now what is wrong.
    final problem = find.descendant(
      of: find.byType(RecoverScreen),
      matching: find.byWidgetPredicate(
        (it) => it is Semantics && (it.properties.liveRegion ?? false),
      ),
    );
    await see(problem);
    expect(await found.user(), UserState.missing);
    // The button has taken the keyboard away from it.
    await tap(field);
    await tester.enterText(field, key.toLowerCase().replaceAll('-', ' '));
    await tester.pumpAndSettle();
    await tap(on<RecoverScreen>(FilledButton));
    await until(
      'the user',
      () async => await found.user() == UserState.registered,
    );
    expect((await found.nickname()).name, 'ann_$last');
    expect((await found.profile()).name, 'Ann');
    await until('the welcome', () async => field.evaluate().isEmpty);
    await tap(on<RecoverScreen>(FilledButton));
    await until(
      'the chats',
      () async => find.byType(RecoverScreen).evaluate().isEmpty,
    );

    // She writes to Bob, for whom she is the same person.
    final his = (await found.search(name: 'bob_$last')).found.single;
    await found.request(
      code: his.code,
      name: 'Bob',
      yourName: 'Ann',
      text: 'It is me',
    );
    await until('her request', () async => (await bob.requests()).isNotEmpty);
    await bob.acceptRequest(
      id: (await bob.requests()).single.id,
      yourName: 'Bob',
    );
    await until(
      'the new chat',
      () async => (await found.chats()).single.state == ChatState.ready,
    );
    final states = [for (final chat in await bob.chats()) chat.state];
    expect(states..sort((a, b) => a.index - b.index), hasLength(2));
    expect(states, contains(ChatState.closed));
    // Her old phone, if someone finds it, has nothing left but to read.
    await until(
      'the old one to know',
      () async => (await lost.chats()).single.state == ChatState.closed,
    );
  });
}
