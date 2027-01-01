import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/gate.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_system.dart';

/// The code that keeps others out of the app. A page in a browser has none.
void main() {
  late FakeSystem system;
  setUp(() {
    system = FakeSystem();
    TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed);
  });

  Future<void> settle(WidgetTester tester) async {
    for (var frame = 0; frame < 5; frame++) {
      await tester.pump(const Duration(milliseconds: 300));
    }
  }

  Future<FakeTacita> start(
    WidgetTester tester, {
    int after = 0,
    bool fingerprint = false,
    bool locked = true,
  }) async {
    tester.view.physicalSize = const Size(360, 780);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita()..add('Bob', ChatState.ready);
    if (locked) {
      tacita
        ..code = '1234'
        ..codeLock = AppLock(after: after, system: fingerprint);
    }
    await tester.pumpWidget(
      TacitaApp(open: () async => tacita.opened, system: system.attach(tester)),
    );
    await settle(tester);
    return tacita;
  }

  Future<void> tap(WidgetTester tester, Finder finder) async {
    await tester.ensureVisible(finder);
    await tester.pump();
    await tester.tap(finder);
    await settle(tester);
  }

  Future<void> enter(WidgetTester tester, String code) async {
    await tester.enterText(find.byType(TextField).last, code);
    await tap(tester, find.widgetWithText(FilledButton, 'Open'));
  }

  Future<void> leave(WidgetTester tester) async {
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.paused,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    await settle(tester);
  }

  Future<void> comeBack(WidgetTester tester) async {
    for (final state in [
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    await settle(tester);
  }

  testWidgets('nothing can be seen without the code', (tester) async {
    system.on = true;
    final tacita = await start(tester);
    expect(find.text('Tacita is locked'), findsOneWidget);
    expect(find.text('Bob'), findsNothing);
    // What arrives is told, as if nobody were there.
    tacita.unread['Bob'] = 1;
    tacita.update(AppUpdate.chats);
    await settle(tester);
    expect(system.shown, {'Bob': 1});

    await enter(tester, '0000');
    expect(find.text('This is not the code.'), findsOneWidget);
    for (var time = 0; time < 4; time++) {
      await enter(tester, '0000');
    }
    expect(find.textContaining('Too many wrong codes'), findsOneWidget);
    await enter(tester, '1234');
    expect(find.text('Bob'), findsOneWidget);
    expect(find.text('Tacita is locked'), findsNothing);
  }, skip: inBrowser);

  testWidgets('it locks again when the app is left', (tester) async {
    await start(tester);
    await enter(tester, '1234');
    await tap(tester, find.text('Bob'));
    await tester.enterText(find.byType(TextField), 'half a sen');
    // A question of the system over the app does not count.
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    await settle(tester);
    expect(find.text('Tacita is locked'), findsNothing);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await leave(tester);
    await comeBack(tester);
    expect(find.text('half a sen'), findsNothing);

    // The button that goes back leaves the app: it must not touch what is below.
    var left = false;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        left |= call.method == 'SystemNavigator.pop';
        return null;
      },
    );
    await tester.binding.handlePopRoute();
    await settle(tester);
    expect(left, isTrue);
    await enter(tester, '1234');
    expect(find.text('half a sen'), findsOneWidget);
  }, skip: inBrowser);

  testWidgets('it can wait before it locks', (tester) async {
    await start(tester, after: 3600);
    await enter(tester, '1234');
    await leave(tester);
    await comeBack(tester);
    expect(find.text('Bob'), findsOneWidget);
  }, skip: inBrowser);

  testWidgets('on a computer it locks when nobody uses it', (tester) async {
    var now = DateTime(2026);
    Future<void> pass(int seconds) async {
      now = now.add(Duration(seconds: seconds));
      await tester.pump(Duration(seconds: seconds));
    }

    final tacita = FakeTacita()
      ..code = '1234'
      ..codeLock = const AppLock(after: 60, system: false);
    final gate = Gate(tacita, null, now: () => now);
    addTearDown(gate.dispose);
    await gate.open();
    expect(await gate.tryCode('1234'), isNull);
    await pass(50);
    gate.touch();
    await pass(50);
    expect(gate.locked, isFalse);
    // Another window is in front, which changes nothing.
    gate.setAttended(false);
    await pass(9);
    expect(gate.locked, isFalse);
    await pass(2);
    expect(gate.locked, isTrue);

    // Someone who sets the clock back gains nothing.
    await gate.tryCode('1234');
    now = now.subtract(const Duration(days: 1));
    gate.setAttended(true);
    expect(gate.locked, isTrue);
  }, variant: TargetPlatformVariant.only(TargetPlatform.linux));

  testWidgets('a fingerprint is enough, if it is allowed', (tester) async {
    system.recognises = true;
    await start(tester, fingerprint: true);
    expect(system.asks, 1);
    expect(find.text('Bob'), findsOneWidget);

    system.owner = false;
    await leave(tester);
    await comeBack(tester);
    expect(find.text('Tacita is locked'), findsOneWidget);
    system.owner = true;
    await tap(tester, find.byIcon(Icons.fingerprint));
    expect(find.text('Bob'), findsOneWidget);
  }, skip: inBrowser);

  testWidgets('the code is chosen, changed and taken away', (tester) async {
    system.recognises = true;
    final tacita = await start(tester, locked: false);
    expect(find.text('Bob'), findsOneWidget);
    await tap(tester, find.byTooltip('Profile'));
    await tester.scrollUntilVisible(
      find.text('App lock'),
      200,
      scrollable: find
          .descendant(
            of: find.byType(ListView).last,
            matching: find.byType(Scrollable),
          )
          .first,
    );
    await tap(tester, find.text('App lock'));
    await tap(tester, find.text('Choose a code'));

    Finder field(String label) => find.widgetWithText(TextField, label);
    Future<void> save(String first, String again) async {
      await tester.enterText(field('New code'), first);
      await tester.enterText(field('New code again'), again);
      await tap(tester, find.text('Save'));
    }

    await save('1234', '1235');
    expect(find.text('The two codes are different.'), findsOneWidget);
    await save('123', '123');
    expect(find.text('The code has from 4 to 32 digits.'), findsOneWidget);
    await save('1234', '1234');
    expect(tacita.code, '1234');
    expect(tacita.codeLock?.system, isTrue);

    await tap(tester, find.text('When to lock'));
    await tap(tester, find.text('As soon as you leave the app'));
    expect(tacita.codeLock?.after, 0);
    await tap(tester, find.byType(Switch));
    expect(tacita.codeLock?.system, isFalse);

    // Who finds it open cannot change the code.
    await tap(tester, find.text('Change the code'));
    await tester.enterText(field('Current code'), '0000');
    await save('5678', '5678');
    expect(find.text('This is not the code.'), findsOneWidget);
    expect(tacita.code, '1234');
    await tester.enterText(field('Current code'), '1234');
    await save('5678', '5678');
    expect(tacita.code, '5678');

    await tap(tester, find.text('Lock now'));
    expect(find.text('Tacita is locked'), findsOneWidget);
    await enter(tester, '5678');
    await tap(tester, find.text('Remove the code'));
    await tester.enterText(field('Code'), '5678');
    await tap(tester, find.text('Remove the code').last);
    expect(tacita.code, isNull);
    expect(find.text('Choose a code'), findsOneWidget);
  }, skip: inBrowser);
}
