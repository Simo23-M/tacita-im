// Registering on the global relay, which comes before everything else. A page in a browser
// leaves it to the device. See ADR 0041.

import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_system.dart';

const _global = 'key@tacita.example:443';

void main() {
  Future<void> tap(WidgetTester tester, Finder finder) async {
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.tap(finder);
    await tester.pumpAndSettle();
  }

  Future<FakeTacita> start(
    WidgetTester tester, {
    void Function(FakeTacita)? prepare,
    FakeSystem? system,
    Size size = const Size(400, 1400),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita()
      ..globalAddress = _global
      ..relayList.insert(0, _global);
    prepare?.call(tacita);
    await tester.pumpWidget(
      TacitaApp(
        open: () async => tacita.opened,
        system: (system ?? FakeSystem()).attach(tester),
      ),
    );
    await tester.pumpAndSettle();
    return tacita;
  }

  final create = find.widgetWithText(FilledButton, 'Create user');

  Future<void> fill(WidgetTester tester, String name, String nickname) async {
    await tester.enterText(find.byType(TextField).first, name);
    await tester.enterText(find.byType(TextField).last, nickname);
    await tester.pumpAndSettle();
  }

  void registered(FakeTacita tacita) => tacita.ownNickname = const NicknameInfo(
    name: 'ann',
    host: 'global',
    here: true,
    lost: false,
  );

  testWidgets('nothing can be done before there is a user', (tester) async {
    final tacita = await start(tester);
    expect(find.text('Create your user'), findsOneWidget);
    expect(find.text('Create an invite'), findsNothing);
    bool ready() => tester.widget<FilledButton>(create).onPressed != null;
    expect(ready(), isFalse);
    await fill(tester, 'Ann', '');
    expect(ready(), isFalse);
    await fill(tester, '', 'ann');
    expect(ready(), isFalse);

    // Someone else has it.
    tacita.people['ann'] = const [];
    await fill(tester, 'Ann', 'ann');
    await tap(tester, create);
    expect(find.textContaining('already has this nickname'), findsOneWidget);
    expect(find.text('Create your user'), findsOneWidget);
    // There is nothing to go back to.
    expect(find.text('See the chats, and create it later'), findsNothing);

    await fill(tester, 'Ann', 'ann_1');
    await tap(tester, create);
    // What comes next is in recovery_test.dart.
    await tap(tester, find.text('Not now'));
    expect(find.text('Create your user'), findsNothing);
    expect(find.text('Create an invite'), findsOneWidget);
    expect(tacita.ownNickname.name, 'ann_1');
    expect((await tacita.profile()).name, 'Ann');
    // They are not new any more.
    expect(find.text('Use an account I already have'), findsNothing);
  }, skip: inBrowser);

  testWidgets('the picture can be chosen at once', (tester) async {
    final tacita = await start(
      tester,
      system: FakeSystem()..picture = Uint8List.fromList([1, 2]),
    );
    await tap(tester, find.text('Add a picture'));
    expect((await tacita.profile()).picture, isNotEmpty);
    expect(find.text('Create your user'), findsOneWidget);
  }, skip: inBrowser);

  testWidgets('another device enters the account instead', (tester) async {
    await start(tester);
    await tap(tester, find.text('Use an account I already have'));
    expect(find.textContaining('On your first device open'), findsOneWidget);
  }, skip: inBrowser);

  for (final size in const [Size(400, 1400), Size(1000, 1000)]) {
    testWidgets('who comes from before keeps the chats at $size', (
      tester,
    ) async {
      final system = FakeSystem();
      final tacita = await start(
        tester,
        system: system,
        size: size,
        prepare: (it) {
          it.add('Bob', ChatState.ready);
          it.ownNickname = const NicknameInfo(
            name: 'ann',
            host: 'global',
            here: true,
            lost: true,
          );
        },
      );
      expect(find.text('Bob'), findsNothing);
      expect(find.textContaining('Someone else has @ann'), findsOneWidget);
      // The relay does not answer.
      tacita.failure = Problem.relayUnreachable;
      await fill(tester, 'Ann', 'anna');
      await tap(tester, create);
      tacita.failure = null;
      await tap(tester, find.text('See the chats, and create it later'));
      expect(find.text('Bob'), findsWidgets);
    }, skip: inBrowser);
  }

  testWidgets('a user can be deleted, and then another is needed', (
    tester,
  ) async {
    final tacita = await start(
      tester,
      prepare: (it) {
        registered(it);
        it.add('Bob', ChatState.ready);
      },
    );
    await tap(tester, find.byTooltip('Profile'));
    expect(find.text('@ann on global'), findsOneWidget);
    await tap(tester, find.text('Nickname'));
    expect(find.text('Give it up'), findsNothing);
    await tap(tester, find.text('Delete my user'));
    expect(find.textContaining('you must create another user'), findsOneWidget);
    await tap(tester, find.text('Delete my user').last);
    expect(tacita.ownNickname.name, isNull);
    expect(find.text('Create your user'), findsOneWidget);
  }, skip: inBrowser);

  testWidgets('the nickname can be changed, on the same relay', (tester) async {
    final tacita = await start(tester, prepare: registered);
    await tap(tester, find.byTooltip('Profile'));
    await tap(tester, find.text('Nickname'));
    await tap(tester, find.text('Change it'));
    expect(find.text('Another relay'), findsNothing);
    await tester.enterText(find.byType(TextField), 'anna');
    await tester.pumpAndSettle();
    await tap(tester, find.text('Take it'));
    expect(find.text('@anna'), findsOneWidget);
    expect(tacita.ownNickname.name, 'anna');
  });

  testWidgets('the id and the global relay cannot be removed', (tester) async {
    await start(
      tester,
      prepare: (it) {
        registered(it);
        it.ownId = 'TACITA:FIRST';
      },
    );
    await tap(tester, find.byTooltip('More'));
    await tap(tester, find.text('Share my contact'));
    expect(find.text('Change ID'), findsOneWidget);
    expect(find.text('Remove ID'), findsNothing);
    await tester.pageBack();
    await tester.pumpAndSettle();
    await tap(tester, find.byTooltip('More'));
    await tap(tester, find.text('Relays'));
    expect(find.textContaining('Where people are registered'), findsOneWidget);
    expect(find.textContaining('tacita.example:443'), findsWidgets);
    // The other can.
    expect(find.byIcon(Icons.close), findsOneWidget);
  });

  testWidgets('people are looked for in one place', (tester) async {
    await start(tester, prepare: registered);
    await tap(tester, find.bySemanticsLabel('Search a nickname'));
    expect(find.text('Write the whole nickname.'), findsOneWidget);
    await tester.enterText(find.byType(TextField), 'bob');
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await tester.pumpAndSettle();
    expect(find.text('Nobody is called @bob.'), findsOneWidget);
  });

  testWidgets('it fits a small screen, with large letters', (tester) async {
    tester.platformDispatcher
      ..localesTestValue = const [Locale('it')]
      ..textScaleFactorTestValue = 2;
    addTearDown(tester.platformDispatcher.clearAllTestValues);
    await start(tester, size: const Size(320, 480));
    expect(find.text('Crea il tuo utente'), findsOneWidget);
    await tester.scrollUntilVisible(
      find.text('Crea utente'),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    expect(tester.takeException(), isNull);
  }, skip: inBrowser);

  testWidgets('a page shows the chats all the same', (tester) async {
    await start(tester, prepare: (it) => it.add('Bob', ChatState.ready));
    expect(find.text('Create your user'), findsNothing);
    expect(find.text('Bob'), findsOneWidget);
  }, skip: !inBrowser);

  testWidgets('a page cannot delete the user', (tester) async {
    await start(tester, prepare: registered);
    await tap(tester, find.byTooltip('Profile'));
    await tap(tester, find.text('Nickname'));
    expect(find.text('Change it'), findsOneWidget);
    expect(find.text('Delete my user'), findsNothing);
  }, skip: !inBrowser);
}
