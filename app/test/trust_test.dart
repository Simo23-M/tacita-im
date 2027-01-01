import 'package:camera_platform_interface/camera_platform_interface.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/badge.dart';
import 'package:tacita/src/qr_view.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_camera.dart';
import 'fake_system.dart';

const shop = Company(domain: 'shop.example', proven: true);

void main() {
  Future<FakeTacita> start(
    WidgetTester tester, [
    void Function(FakeTacita)? prepare,
    Size size = const Size(360, 780),
  ]) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed);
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

  Future<void> tap(WidgetTester tester, Finder finder) async {
    if (finder.evaluate().isEmpty) {
      await tester.dragUntilVisible(
        finder,
        find.byType(ListView).last,
        const Offset(0, -100),
      );
    }
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.tap(finder);
    await tester.pumpAndSettle();
  }

  group('comparing codes', () {
    Future<FakeTacita> details(WidgetTester tester) async {
      final tacita = await start(
        tester,
        (it) => it.add('Bob', ChatState.ready, ['hi'.from(outgoing: false)]),
      );
      expect(find.byTooltip('Codes compared'), findsNothing);
      await tap(tester, find.text('Bob'));
      await tap(tester, find.byTooltip('Details'));
      return tacita;
    }

    testWidgets('by hand gives a badge that can be taken back', (tester) async {
      final tacita = await details(tester);
      await tap(tester, find.byType(Switch));
      expect(tacita.verified, {'Bob'});
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(find.byTooltip('Codes compared'), findsOneWidget);
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(find.byTooltip('Codes compared'), findsOneWidget);

      await tap(tester, find.text('Bob'));
      await tap(tester, find.byTooltip('Details'));
      await tap(tester, find.byType(Switch));
      expect(tacita.verified, isEmpty);
    });

    testWidgets('a problem is shown and nothing is claimed', (tester) async {
      final tacita = await details(tester);
      tacita.failure = Problem.storage;
      await tap(tester, find.byType(Switch));
      expect(tester.widget<Switch>(find.byType(Switch)).value, isFalse);
      final problem = find.textContaining('could not save');
      await tester.dragUntilVisible(
        problem,
        find.byType(ListView).last,
        const Offset(0, -100),
      );
    });

    testWidgets('with the camera says how it went', (tester) async {
      final camera = FakeCamera();
      CameraPlatform.instance = camera;
      final tacita = await details(tester);
      await tap(tester, find.text('Compare with the camera'));
      expect(find.byType(QrView), findsOneWidget);

      await tap(tester, find.text('Scan their code'));
      camera.show(goodInvite);
      await tester.pumpAndSettle();
      expect(find.textContaining('not the code from'), findsOneWidget);
      camera.show('other');
      await tester.pumpAndSettle();
      expect(find.textContaining('do not write here'), findsOneWidget);
      expect(tacita.verified, isEmpty);

      await tap(tester, find.text('Scan their code'));
      camera.show('same');
      await tester.pumpAndSettle();
      expect(find.textContaining('nobody is between you'), findsOneWidget);
      expect(find.textContaining('do not write here'), findsNothing);
      expect(tacita.verified, {'Bob'});
      expect(camera.open, 0);
    }, skip: inBrowser);
  });

  testWidgets('someone verified is marked in groups too', (tester) async {
    final people = [
      member('Me', you: true),
      member('Bob', verified: true),
      member('Eve'),
    ];
    await start(tester, (it) => it.addGroup('Trip', groupOf(members: people)));
    await tap(tester, find.text('Trip'));
    await tap(tester, find.byTooltip('Details'));
    expect(find.byType(VerifiedBadge), findsOneWidget);
    final row = find.ancestor(
      of: find.byType(VerifiedBadge),
      matching: find.byType(ListTile),
    );
    expect(find.descendant(of: row, matching: find.text('Bob')), findsOne);
  });

  group('a company', () {
    void add(FakeTacita it, {Company company = shop}) {
      it.add('id', ChatState.ready);
      it.chatList.last = it.unnamed(it.chatList.last);
      it.theirNames['id'] = 'Your Bank';
      it.companies['id'] = company;
    }

    testWidgets('is called by its domain and not by the name it gives', (
      tester,
    ) async {
      final tacita = await start(tester, add);
      expect(find.text('Your Bank'), findsNothing);
      expect(find.text('shop.example'), findsOneWidget);
      expect(find.byTooltip('Verified company: shop.example'), findsOneWidget);
      await tap(tester, find.text('shop.example'));
      expect(find.textContaining('only after you do'), findsOneWidget);

      // With a name of this person's choice the domain is still there.
      await tacita.rename(chat: 'id', name: 'The shop');
      tacita.update(AppUpdate.chats);
      await tester.pumpAndSettle();
      expect(find.text('The shop'), findsOneWidget);
      expect(find.text('shop.example'), findsOneWidget);

      await tap(tester, find.byTooltip('Details'));
      final proven = find.textContaining('does control this web domain');
      await tester.dragUntilVisible(
        proven,
        find.byType(ListView).last,
        const Offset(0, -100),
      );
      expect(find.byType(Switch), findsNothing);
    });

    testWidgets('never loses the end of its domain', (tester) async {
      const long = Company(domain: 'a-rather-long-name.example', proven: true);
      await start(tester, (it) => add(it, company: long));
      bool cut() => tester
          .renderObjectList<RenderParagraph>(find.byType(RichText))
          .where((text) => text.text.toPlainText() == long.domain)
          .any((text) => text.didExceedMaxLines);
      expect(cut(), isFalse);
      await tap(tester, find.text(long.domain));
      expect(cut(), isFalse);
      expect(find.widgetWithText(FittedBox, long.domain), findsOneWidget);
    });

    testWidgets('that was not verified lately says so', (tester) async {
      const old = Company(domain: 'shop.example', proven: false);
      await start(tester, (it) => add(it, company: old));
      expect(
        find.byTooltip('shop.example, to be verified again'),
        findsOneWidget,
      );
      await tap(tester, find.text('shop.example'));
      await tap(tester, find.byTooltip('Details'));
      final warning = find.textContaining('may have changed owner');
      await tester.dragUntilVisible(
        warning,
        find.byType(ListView).last,
        const Offset(0, -100),
      );
    });

    testWidgets('cannot be invited to a group', (tester) async {
      await start(tester, add);
      await tap(tester, find.byTooltip('New chat'));
      expect(find.text('New group'), findsNothing);
    });

    testWidgets('is blocked from the chat, after asking', (tester) async {
      final tacita = await start(tester, add);
      await tap(tester, find.text('shop.example'));
      await tap(tester, find.byTooltip('Block'));
      expect(find.text('Block shop.example?'), findsOneWidget);
      await tap(tester, find.text('Cancel'));
      expect(tacita.blocked, isEmpty);
      tacita.failure = Problem.storage;
      await tap(tester, find.byTooltip('Block'));
      await tap(tester, find.widgetWithText(TextButton, 'Block'));
      expect(find.textContaining('could not save'), findsWidgets);
      tacita.failure = null;
      await tap(tester, find.byTooltip('Block'));
      await tap(tester, find.widgetWithText(TextButton, 'Block'));
      expect(tacita.blocked, {'id'});
      expect(find.textContaining('You blocked this chat'), findsOneWidget);
      expect(find.byType(TextField), findsNothing);
      expect(find.byTooltip('Block'), findsNothing);
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(find.text('Blocked'), findsOneWidget);
    });
  });

  testWidgets('a person is blocked from the details', (tester) async {
    final tacita = await start(tester, (it) => it.add('Bob', ChatState.ready));
    await tap(tester, find.text('Bob'));
    expect(find.byTooltip('Block'), findsNothing);
    await tap(tester, find.byTooltip('Details'));
    await tap(tester, find.widgetWithText(OutlinedButton, 'Block'));
    await tap(tester, find.widgetWithText(TextButton, 'Block'));
    expect(tacita.blocked, {'Bob'});
    expect(find.widgetWithText(OutlinedButton, 'Block'), findsNothing);
  });

  group('company mode', () {
    Future<FakeTacita> open(WidgetTester tester) async {
      final tacita = await start(tester);
      await tap(tester, find.byTooltip('Profile'));
      await tester.drag(find.byType(ListView).last, const Offset(0, -900));
      await tester.pumpAndSettle();
      await tap(tester, find.text('Company mode'));
      return tacita;
    }

    testWidgets('shows what to publish and then verifies it', (tester) async {
      final tacita = await open(tester);
      await tester.enterText(find.byType(TextField), 'shop');
      await tap(tester, find.text('Next'));
      expect(find.textContaining('not a web domain'), findsOneWidget);
      await tester.enterText(find.byType(TextField), 'shop.example');
      await tap(tester, find.text('Next'));
      expect(find.text('_tacita.shop.example'), findsOneWidget);

      String? copied;
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        (call) async {
          if (call.method == 'Clipboard.setData') {
            copied = (call.arguments as Map)['text'] as String;
          }
          return null;
        },
      );
      await tap(tester, find.byTooltip('Copy Value'));
      expect(copied, 'tacita=0707');

      tacita.failure = Problem.noRecord;
      await tap(tester, find.widgetWithText(FilledButton, 'Verify'));
      expect(find.textContaining('not there yet'), findsOneWidget);
      expect(find.text('_tacita.shop.example'), findsOneWidget);
      tacita.failure = null;
      await tap(tester, find.widgetWithText(FilledButton, 'Verify'));
      expect(tacita.ownDomain, 'shop.example');
      expect(find.text('You are verified as shop.example'), findsOneWidget);

      await tap(tester, find.text('Leave company mode'));
      expect(tacita.ownDomain, isNull);
      expect(find.byType(TextField), findsOneWidget);
    });

    testWidgets('the record is that of the domain on the screen', (
      tester,
    ) async {
      await open(tester);
      await tester.enterText(find.byType(TextField), 'shop.example');
      await tap(tester, find.text('Next'));
      await tester.enterText(find.byType(TextField), 'shop.example2');
      await tester.pumpAndSettle();
      expect(find.text('_tacita.shop.example'), findsNothing);
      expect(find.text('Next'), findsOneWidget);
    });

    testWidgets('writing waits for the other person', (tester) async {
      final tacita = await start(tester, (it) {
        it.add('Ann', ChatState.ready);
        it.waiting.add('Ann');
      });
      await tap(tester, find.text('Ann'));
      expect(find.byType(TextField), findsNothing);
      expect(find.textContaining('You can write when'), findsOneWidget);
      tacita.waiting.clear();
      tacita.update(AppUpdate.chats);
      await tester.pumpAndSettle();
      expect(find.byType(TextField), findsOneWidget);
    });
  });

  test('a long domain keeps the end, which says whose it is', () {
    expect(shortDomain('shop.example'), 'shop.example');
    final trick = 'bank.example.${'a' * 30}.evil.example';
    final short = shortDomain(trick);
    expect(short, hasLength(32));
    expect(short, endsWith('.evil.example'));
    expect(short, isNot(contains('bank')));
  });

  testWidgets('large text fits on a small screen in both languages', (
    tester,
  ) async {
    tester.platformDispatcher.textScaleFactorTestValue = 1.6;
    addTearDown(tester.platformDispatcher.clearAllTestValues);
    final long = '${'long.' * 20}shop.example';
    for (final locale in const [Locale('en'), Locale('it')]) {
      tester.platformDispatcher.localesTestValue = [locale];
      await tester.pumpWidget(const SizedBox());
      await start(tester, (it) {
        it.add('A name that is rather long', ChatState.ready);
        it.companies['A name that is rather long'] = Company(
          domain: long,
          proven: true,
        );
        it.ownDomain = long;
      }, const Size(320, 568));
      await tap(tester, find.text('A name that is rather long'));
      await tap(tester, find.byIcon(Icons.info_outline));
      await tester.drag(find.byType(ListView).last, const Offset(0, -700));
      await tester.pumpAndSettle();
      for (var i = 0; i < 2; i++) {
        await tester.tap(find.byType(BackButton));
        await tester.pumpAndSettle();
      }
      await tap(tester, find.byIcon(Icons.more_vert));
      await tap(tester, find.byType(MenuItemButton).last);
    }
    // An overflow fails the test by itself.
  });
}
