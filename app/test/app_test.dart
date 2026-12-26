import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';

void main() {
  Future<FakeTacita> start(
    WidgetTester tester, [
    void Function(FakeTacita)? prepare,
  ]) async {
    final tacita = FakeTacita();
    prepare?.call(tacita);
    await tester.pumpWidget(TacitaApp(open: () async => tacita));
    await tester.pumpAndSettle();
    return tacita;
  }

  testWidgets('an invite is created and shown', (tester) async {
    await start(tester);
    expect(find.text('No chats yet'), findsOneWidget);
    await tester.tap(find.text('Create an invite'));
    await tester.pumpAndSettle();
    expect(find.text(goodRelay), findsOneWidget, reason: 'proposed again');
    await tester.enterText(find.byType(TextField).first, 'Bob');
    await tester.tap(find.text('Create'));
    await tester.pumpAndSettle();
    expect(find.text(goodInvite), findsOneWidget);

    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(find.text('Bob'), findsOneWidget);
  });

  testWidgets('a wrong relay is explained and nothing typed is lost', (
    tester,
  ) async {
    await start(tester);
    await tester.tap(find.text('Create an invite'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField).last, 'relay.example');
    await tester.tap(find.text('Create'));
    await tester.pumpAndSettle();
    expect(find.textContaining('not a relay address'), findsOneWidget);
    expect(find.text('relay.example'), findsOneWidget);
  });

  testWidgets('the relay is shown before an invite is accepted', (
    tester,
  ) async {
    final tacita = await start(tester);
    await tester.tap(find.text('I have an invite'));
    await tester.pumpAndSettle();
    final field = find.byType(TextField).last;
    await tester.enterText(field, goodInvite);
    await tester.tap(find.text('Next'));
    await tester.pumpAndSettle();
    expect(find.text('relay.example'), findsOneWidget);
    expect(find.textContaining('sees your IP address'), findsOneWidget);
    expect(tacita.chatList, isEmpty);

    // Changing the invite asks again.
    await tester.enterText(field, 'other');
    await tester.pumpAndSettle();
    expect(find.text('Accept'), findsNothing);
    await tester.enterText(field, goodInvite);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Next'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Accept'));
    await tester.pumpAndSettle();
    expect(find.text('You are connected'), findsOneWidget);
  });

  testWidgets('messages are sent, received and marked while waiting', (
    tester,
  ) async {
    final tacita = await start(tester, (tacita) {
      tacita.add('Bob', ChatState.ready, ['ciao'.from(outgoing: false)]);
    });
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), '  eccomi  ');
    await tester.tap(find.byTooltip('Send'));
    await tester.pumpAndSettle();
    expect(tacita.sent, ['eccomi']);
    expect(find.text('eccomi'), findsOneWidget);
    expect(find.byIcon(Icons.schedule), findsOneWidget);

    final messages = tacita.messageLists['Bob']!;
    messages[0] = 'eccomi'.from(outgoing: true);
    messages.insert(0, 'come va?'.from(outgoing: false));
    tacita.update(AppUpdate.chats);
    await tester.pumpAndSettle();
    expect(find.byIcon(Icons.schedule), findsNothing);
    final older = tester.getCenter(find.text('eccomi'));
    expect(tester.getCenter(find.text('come va?')).dy, greaterThan(older.dy));
  });

  testWidgets('a text that cannot be sent stays in the field', (tester) async {
    final tacita = await start(tester, (tacita) {
      tacita.add('Bob', ChatState.ready);
    });
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    tacita.failure = Problem.messageTooLong;
    await tester.enterText(find.byType(TextField), 'long');
    await tester.tap(find.byTooltip('Send'));
    await tester.pumpAndSettle();
    expect(find.textContaining('too long'), findsOneWidget);
    expect(find.text('long'), findsOneWidget);
  });

  testWidgets('older messages load while scrolling', (tester) async {
    await start(tester, (tacita) {
      tacita.add('Bob', ChatState.ready, [
        for (var i = 0; i < 250; i++) 'number $i'.from(outgoing: i.isEven),
      ]);
    });
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    expect(find.text('number 0'), findsOneWidget);
    await tester.scrollUntilVisible(
      find.text('number 249'),
      400,
      scrollable: find.byType(Scrollable).first,
      maxScrolls: 200,
    );
  });

  testWidgets('connection problems are shown until they end', (tester) async {
    final tacita = await start(tester, (tacita) {
      tacita.add('Bob', ChatState.ready);
    });
    tacita.update(AppUpdate.offline);
    await tester.pumpAndSettle();
    expect(find.textContaining('Offline'), findsOneWidget);
    tacita.update(AppUpdate.wrongRelay);
    await tester.pumpAndSettle();
    expect(find.textContaining('Something else is answering'), findsOneWidget);
    tacita.update(AppUpdate.online);
    tacita.update(AppUpdate.notSaved);
    await tester.pumpAndSettle();
    expect(find.textContaining('cannot save messages'), findsOneWidget);
    tacita.update(AppUpdate.chats);
    await tester.pumpAndSettle();
    expect(find.textContaining('cannot save messages'), findsNothing);
  });

  testWidgets('returning to the app looks for messages', (tester) async {
    final tacita = await start(tester);
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.paused,
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    await tester.pumpAndSettle();
    expect(tacita.refreshes, 1);
  });

  testWidgets('a chat can be renamed and shows both codes', (tester) async {
    await start(tester, (tacita) => tacita.add('Bob', ChatState.ready));
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Details'));
    await tester.pumpAndSettle();
    expect(find.textContaining('11'), findsOneWidget);
    expect(find.textContaining('33'), findsOneWidget);
    await tester.enterText(find.byType(TextField), 'Roberto');
    await tester.tap(find.byTooltip('Save'));
    await tester.pumpAndSettle();
    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(find.text('Roberto'), findsOneWidget);
  });

  testWidgets('a failed start is explained and can be repeated', (
    tester,
  ) async {
    var attempts = 0;
    Future<Tacita> open() async {
      attempts++;
      if (attempts == 1) throw PlatformException(code: 'keystore');
      return FakeTacita();
    }

    await tester.pumpWidget(TacitaApp(open: open));
    await tester.pumpAndSettle();
    expect(find.textContaining('does not give back the key'), findsOneWidget);
    await tester.tap(find.text('Try again'));
    await tester.pumpAndSettle();
    expect(find.text('No chats yet'), findsOneWidget);
  });

  testWidgets('large text fits on a small screen in both languages', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(320, 568);
    tester.view.devicePixelRatio = 1;
    tester.platformDispatcher.textScaleFactorTestValue = 1.6;
    addTearDown(tester.view.reset);
    addTearDown(tester.platformDispatcher.clearAllTestValues);
    for (final locale in const [Locale('en'), Locale('it')]) {
      tester.platformDispatcher.localesTestValue = [locale];
      await tester.pumpWidget(const SizedBox());
      await start(tester);
      await tester.tap(find.byType(FilledButton));
      await tester.pumpAndSettle();
    }
    // An overflow fails the test by itself.
  });

  test('every text is translated', () {
    Set<String> keys(String language) {
      final file = File('lib/l10n/app_$language.arb').readAsStringSync();
      final json = jsonDecode(file) as Map<String, dynamic>;
      return json.keys.where((key) => !key.startsWith('@')).toSet();
    }

    expect(keys('it'), keys('en'));
  });
}
