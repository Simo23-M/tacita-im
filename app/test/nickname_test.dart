import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_system.dart';

const _host = 'relay.example';

/// One's own nickname, and finding people by theirs.
void main() {
  Future<void> tap(WidgetTester tester, Finder finder) async {
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.tap(finder);
    await tester.pumpAndSettle();
  }

  Future<FakeTacita> start(
    WidgetTester tester, [
    void Function(FakeTacita)? prepare,
  ]) async {
    tester.view.physicalSize = const Size(400, 1400);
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

  Future<void> search(WidgetTester tester, String text) async {
    await tester.enterText(find.byType(TextField), text);
    await tester.pumpAndSettle();
    await tap(tester, find.textContaining('among people'));
  }

  Future<void> openSearch(WidgetTester tester) =>
      tap(tester, find.bySemanticsLabel('Search').first);

  group('the search', () {
    testWidgets('finds someone, and the first message begins a chat', (
      tester,
    ) async {
      final tacita = await start(tester, (it) {
        it.people['ann'] = const [
          FoundPerson(host: _host, code: goodId, own: false),
        ];
      });
      await openSearch(tester);
      await tester.enterText(find.byType(TextField), 'Ann');
      await tester.pumpAndSettle();
      expect(tacita.searches, isEmpty, reason: 'relays see each search');
      await search(tester, 'Ann');
      expect(tacita.searches, ['Ann']);
      expect(find.text('@ann'), findsOneWidget);
      expect(find.text(_host), findsOneWidget);
      expect(find.textContaining('who took it first'), findsOneWidget);

      await tap(tester, find.text('Write'));
      final send = find.widgetWithText(FilledButton, 'Send');
      expect(tester.widget<FilledButton>(send).onPressed, isNull);
      await tester.enterText(find.byType(TextField).first, 'Hello!');
      await tester.pumpAndSettle();
      await tap(tester, send);
      expect(tacita.chatList.single.name, 'ann');
    });

    testWidgets('says whom one knows already, and who does not answer', (
      tester,
    ) async {
      late String chat;
      await start(tester, (it) {
        it.add('Anna', ChatState.ready);
        chat = it.chatList.single.id;
        it.people['ann'] = [
          FoundPerson(host: 'one', code: goodId, own: false, chat: chat),
          const FoundPerson(host: 'two', code: goodId, own: true),
        ];
        it.silentRelays.add(
          const SilentRelay(host: 'three', problem: Problem.oldRelay),
        );
      });
      await openSearch(tester);
      await search(tester, 'ann');
      expect(find.text('This is you'), findsOneWidget);
      expect(find.textContaining('three: '), findsOneWidget);
      expect(find.text('Write'), findsNothing);
      await tap(tester, find.text('Open the chat'));
      expect(find.text('Anna'), findsOneWidget);
      expect(find.byType(BackButton), findsOneWidget);
    });

    testWidgets('says when there is nobody, or nowhere to look', (
      tester,
    ) async {
      final tacita = await start(tester);
      await openSearch(tester);
      await search(tester, 'nobody');
      expect(find.textContaining('Nobody is called @nobody'), findsOneWidget);
      await search(tester, 'x');
      expect(find.textContaining('3 to 32 letters'), findsOneWidget);
      expect(find.textContaining('Nobody is called'), findsNothing);
      await tap(tester, find.byType(BackButton));
      tacita.relayList.clear();
      await openSearch(tester);
      await tester.enterText(find.byType(TextField), 'nobody');
      await tester.pumpAndSettle();
      expect(find.textContaining('among people'), findsNothing);
      expect(find.textContaining('do not know any relay'), findsOneWidget);
    });
  });

  group('one\'s own', () {
    Future<void> openOwn(WidgetTester tester) async {
      await tap(tester, find.byTooltip('Profile'));
      await tap(tester, find.widgetWithText(ListTile, 'Nickname'));
    }

    testWidgets('is taken, changed and given up', (tester) async {
      final tacita = await start(tester, (it) => it.people['bob'] = const []);
      await openOwn(tester);
      expect(find.textContaining('can guess it'), findsOneWidget);
      await tester.enterText(find.byType(TextField).first, 'bob');
      await tester.pumpAndSettle();
      await tap(tester, find.text('Take it'));
      expect(find.textContaining('already has this nickname'), findsOneWidget);
      await tester.enterText(find.byType(TextField).first, 'ann');
      await tester.pumpAndSettle();
      await tap(tester, find.text('Take it'));
      expect(find.text('@ann'), findsOneWidget);

      await tap(tester, find.text('Change it'));
      // It stays where it is.
      expect(find.text('It will be on $_host, like your ID.'), findsOneWidget);
      await tester.enterText(find.byType(TextField).first, 'anna');
      await tester.pumpAndSettle();
      await tap(tester, find.text('Take it'));
      expect(find.text('@anna'), findsOneWidget);
      await tap(tester, find.byType(BackButton));
      expect(find.text('@anna on $_host'), findsOneWidget);

      await tap(tester, find.widgetWithText(ListTile, 'Nickname'));
      await tap(tester, find.text('Give it up'));
      expect(tacita.ownNickname.name, 'anna');
      await tap(tester, find.text('Give it up').last);
      expect(tacita.ownNickname.name, isNull);
      expect(find.text('Take it'), findsOneWidget);
    });

    testWidgets('can be on another device', (tester) async {
      final tacita = await start(tester, (it) {
        it.ownNickname = const NicknameInfo(
          name: 'ann',
          host: _host,
          here: false,
          lost: false,
        );
      });
      await openOwn(tester);
      expect(find.textContaining('another of your devices'), findsOneWidget);
      await tap(tester, find.text('Receive them here'));
      expect(tacita.ownNickname.here, isTrue);
      expect(find.textContaining('another of your devices'), findsNothing);
    });

    testWidgets('can be lost', (tester) async {
      await start(tester, (it) {
        it.ownNickname = const NicknameInfo(
          name: 'ann',
          host: _host,
          here: true,
          lost: true,
        );
      });
      await openOwn(tester);
      expect(find.textContaining('Someone else has @ann now'), findsOneWidget);
      expect(find.text('Take it'), findsOneWidget);
    });
  });
}
