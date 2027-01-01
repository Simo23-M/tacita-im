// The recovery key, and choosing the global relay. Both belong to the device: a page in a
// browser does not show them. See ADR 0041 and 0042.

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_system.dart';

const _global = 'key@tacita.example:443';

void main() {
  Future<void> tap(WidgetTester tester, Finder finder) async {
    // On a small screen what is far below is not there yet.
    if (finder.evaluate().isEmpty) {
      final page = find.byType(Scrollable).first;
      await tester.scrollUntilVisible(finder, 200, scrollable: page);
    }
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.tap(finder);
    await tester.pumpAndSettle();
  }

  Future<FakeTacita> start(
    WidgetTester tester, {
    void Function(FakeTacita)? prepare,
    Size size = const Size(400, 1400),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita();
    prepare?.call(tacita);
    await tester.pumpWidget(
      TacitaApp(
        open: () async => tacita.opened,
        system: FakeSystem().attach(tester),
      ),
    );
    await tester.pumpAndSettle();
    return tacita;
  }

  void global(FakeTacita tacita) => tacita
    ..globalAddress = _global
    ..relayList.insert(0, _global);

  void registered(FakeTacita tacita) {
    global(tacita);
    tacita.ownNickname = const NicknameInfo(
      name: 'ann',
      host: 'global',
      here: true,
      lost: false,
    );
  }

  Finder button(String text) => find.widgetWithText(FilledButton, text);

  for (final size in const [
    Size(320, 560),
    Size(400, 1400),
    Size(1000, 1000),
  ]) {
    testWidgets('a new user is offered a key at $size', (tester) async {
      final copied = <String>[];
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          if (call.method == 'Clipboard.setData') {
            copied.add((call.arguments as Map)['text'] as String);
          }
          return null;
        },
      );
      final tacita = await start(tester, size: size, prepare: global);
      for (final (index, text) in ['Ann', 'ann'].indexed) {
        final field = find.byType(TextField).at(index);
        final page = find.byType(Scrollable).first;
        await tester.scrollUntilVisible(field, 100, scrollable: page);
        await tester.enterText(field, text);
        await tester.pumpAndSettle();
      }
      await tap(tester, button('Create user'));
      expect(find.text('Recovery key'), findsOneWidget);
      // The relay does not answer.
      tacita.failure = Problem.relayUnreachable;
      await tap(tester, button('Create the key'));
      expect(tacita.recoveryKey, isNull);
      expect(button('Create the key'), findsOneWidget);
      tacita.failure = null;
      await tap(tester, button('Create the key'));
      final key = tacita.recoveryKey!;
      expect(find.text(key), findsOneWidget);
      await tap(tester, find.text('Copy'));
      expect(copied, [key]);
      await tap(tester, button('I have written it down'));
      expect(find.text(key), findsNothing);
      expect(find.text('Create an invite'), findsOneWidget);
    }, skip: inBrowser);
  }

  testWidgets('it can be refused, and made from the profile', (tester) async {
    final tacita = await start(tester, prepare: global);
    await tester.enterText(find.byType(TextField).first, 'Ann');
    await tester.enterText(find.byType(TextField).last, 'ann');
    await tester.pumpAndSettle();
    await tap(tester, button('Create user'));
    await tap(tester, find.text('Not now'));
    expect(tacita.recoveryKey, isNull);
    await tap(tester, find.byTooltip('Profile'));
    expect(find.textContaining('you lose your user'), findsOneWidget);
    await tap(tester, find.text('Recovery key'));
    // They have asked for it, so there is nothing to refuse.
    expect(find.text('Not now'), findsNothing);
    await tap(tester, button('Create the key'));
    final first = tacita.recoveryKey!;
    await tap(tester, button('I have written it down'));
    expect(find.text('You have a recovery key'), findsOneWidget);

    // It is not shown again, and another takes its place.
    await tap(tester, find.text('Recovery key'));
    expect(find.text(first), findsNothing);
    await tap(tester, button('Create a new key'));
    expect(find.textContaining('stops working'), findsOneWidget);
    await tap(tester, find.text('Cancel'));
    expect(tacita.recoveryKey, first);
    await tap(tester, button('Create a new key'));
    await tap(tester, find.text('Create a new key').last);
    expect(tacita.recoveryKey, isNot(first));
    expect(find.text(tacita.recoveryKey!), findsOneWidget);
  }, skip: inBrowser);

  testWidgets('whoever has a key is their user again', (tester) async {
    const key = 'AAAA-BBBB-CCCC-DDDD-EEEE-FFFF-0001';
    await start(
      tester,
      prepare: (it) {
        global(it);
        it.recoveryKey = key;
      },
    );
    await tap(tester, find.text('Recover my user'));
    Future<void> write(String text) async {
      await tester.enterText(find.byType(TextField), text);
      await tester.pumpAndSettle();
      await tap(tester, button('Recover my user'));
    }

    await write('AAAA');
    expect(find.textContaining('Check every character'), findsOneWidget);
    await write(key.replaceAll('0001', '0002'));
    expect(find.textContaining('no user for this key'), findsOneWidget);
    await write(key);
    expect(find.text('Welcome back, @ann'), findsOneWidget);
    await tap(tester, button('Done'));
    expect(find.text('Create an invite'), findsOneWidget);
  }, skip: inBrowser);

  testWidgets('the device that was replaced says so', (tester) async {
    await start(
      tester,
      prepare: (it) {
        registered(it);
        it.moved = true;
        it.add('Bob', ChatState.closed);
      },
    );
    expect(find.textContaining('on another device now'), findsOneWidget);
    expect(find.text('Bob'), findsOneWidget);
    await tap(tester, find.byTooltip('Profile'));
    expect(find.text('Recovery key'), findsNothing);
  });

  testWidgets('without a global relay one can be chosen', (tester) async {
    final tacita = await start(tester, prepare: (it) => it.globalFixed = false);
    await tap(tester, find.text('Create your user'));
    final use = button('Use this relay');
    expect(tester.widget<FilledButton>(use).onPressed, isNull);
    await tester.enterText(find.byType(TextField), 'wrong');
    await tester.pumpAndSettle();
    await tap(tester, use);
    expect(find.textContaining('not a relay address'), findsOneWidget);
    await tester.enterText(find.byType(TextField), ' $_global\n');
    await tester.pumpAndSettle();
    await tap(tester, use);
    expect(tacita.globalAddress, _global);
    expect(button('Create user'), findsOneWidget);

    // It was the wrong one, or there is none after all.
    await tap(tester, find.text('Change the global relay'));
    expect(find.text(_global), findsOneWidget);
    await tap(tester, find.text('Do without'));
    expect(tacita.globalAddress, isNull);
    expect(find.text('Create an invite'), findsOneWidget);
  }, skip: inBrowser);

  testWidgets('it can be changed among the relays', (tester) async {
    final tacita = await start(
      tester,
      prepare: (it) {
        registered(it);
        it.globalFixed = false;
      },
    );
    await tap(tester, find.byTooltip('More'));
    await tap(tester, find.text('Relays'));
    await tap(tester, find.text('Global relay'));
    expect(find.textContaining('Your chats stay'), findsOneWidget);
    await tap(tester, find.text('Do without'));
    expect(tacita.globalAddress, isNull);
    // Still where they were.
    expect(find.text('None'), findsOneWidget);
  }, skip: inBrowser);

  testWidgets('the one of the app cannot be changed', (tester) async {
    await start(tester, prepare: global);
    expect(find.text('Change the global relay'), findsNothing);
  }, skip: inBrowser);

  testWidgets('a page leaves all this to the device', (tester) async {
    await start(
      tester,
      prepare: (it) {
        registered(it);
        it.globalFixed = false;
      },
    );
    await tap(tester, find.byTooltip('More'));
    await tap(tester, find.text('Relays'));
    expect(find.text('Global relay'), findsNothing);
    await tester.pageBack();
    await tester.pumpAndSettle();
    await tap(tester, find.byTooltip('Profile'));
    expect(find.text('Recovery key'), findsNothing);
  }, skip: !inBrowser);
}
