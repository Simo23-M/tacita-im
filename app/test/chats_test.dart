import 'package:flutter/gestures.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/mention.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_system.dart';

/// Editing, forwarding and mentioning, keeping chats in their place, finding what was said,
/// and copying it all.
void main() {
  late FakeSystem system;
  setUp(() {
    system = FakeSystem();
    TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed);
  });

  Future<void> settle(WidgetTester tester) async {
    for (var frame = 0; frame < 6; frame++) {
      await tester.pump(const Duration(milliseconds: 300));
    }
  }

  Future<FakeTacita> start(
    WidgetTester tester,
    void Function(FakeTacita) prepare,
  ) async {
    tester.view.physicalSize = const Size(400, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita();
    prepare(tacita);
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

  Future<void> menu(WidgetTester tester, Finder finder) async {
    final place = tester.getTopLeft(finder) - const Offset(6, 4);
    await tester.tapAt(place, buttons: kSecondaryButton);
    await settle(tester);
  }

  Future<void> write(WidgetTester tester, String text) async {
    await tester.enterText(find.byType(TextField), text);
    await settle(tester);
  }

  String written(WidgetTester tester) =>
      tester.widget<TextField>(find.byType(TextField)).controller!.text;

  group('editing', () {
    testWidgets('gives back what was being written', (tester) async {
      final tacita = await start(
        tester,
        (it) => it.add('Bob', ChatState.ready, [
          'at 8'.from(outgoing: true, number: 3),
          'when?'.from(outgoing: false, number: 2),
        ]),
      );
      await tap(tester, find.text('Bob'));
      await write(tester, 'half a tho');
      await menu(tester, find.text('at 8'));
      await tap(tester, find.text('Edit'));
      expect(written(tester), 'at 8');
      await tap(tester, find.byTooltip('Stop editing'));
      expect(written(tester), 'half a tho');
      await menu(tester, find.text('at 8'));
      await tap(tester, find.text('Edit'));
      await write(tester, ' ');
      await tap(tester, find.byTooltip('Send'));
      expect(tacita.acts, isEmpty, reason: 'nothing to read');
      await write(tester, 'at 9');
      await tap(tester, find.byTooltip('Send'));
      expect(tacita.acts, ['edit 3 at 9']);
      expect(tacita.sent, isEmpty);
      expect(written(tester), 'half a tho');
      expect(find.textContaining('Editing a message'), findsNothing);
      await menu(tester, find.text('when?'));
      expect(find.text('Edit'), findsNothing);
    });

    testWidgets('has a time', (tester) async {
      final now = DateTime.now().millisecondsSinceEpoch ~/ 1000;
      final tacita = await start(
        tester,
        (it) => it.add('Bob', ChatState.ready, [
          'new'.from(outgoing: true, number: 3, editableUntil: now + 600),
          'old'.from(outgoing: true, number: 2, editableUntil: now - 1),
        ]),
      );
      await tap(tester, find.text('Bob'));
      await menu(tester, find.text('old'));
      expect(find.text('Edit'), findsNothing);
      expect(find.text('Delete'), findsOneWidget);
      await tester.tapAt(const Offset(5, 5));
      await settle(tester);

      await menu(tester, find.text('new'));
      await tap(tester, find.text('Edit'));
      final until = DateTime.fromMillisecondsSinceEpoch((now + 600) * 1000);
      expect(
        find.text(
          'Editing a message, until ${DateFormat.Hm('en').format(until)}',
        ),
        findsOneWidget,
      );
      // It may be over before it is sent. What was written stays.
      await write(tester, 'newer');
      tacita.failure = Problem.tooLate;
      await tap(tester, find.byTooltip('Send'));
      expect(find.textContaining('for 15 minutes'), findsOneWidget);
      expect(written(tester), 'newer');
    });

    group('of what had been read', () {
      final messages = [
        for (var number = 60; number > 0; number--)
          'line $number'.from(
            outgoing: false,
            number: number,
            edited: number == 5,
          ),
      ];
      const revised = Revised(count: 1, last: 5);

      testWidgets('shows in the list, and leads to it', (tester) async {
        final tacita = await start(tester, (it) {
          it.add('Bob', ChatState.ready, messages);
          it.revised['Bob'] = revised;
        });
        expect(
          find.bySemanticsLabel(RegExp('A message was edited')),
          findsOneWidget,
        );
        await tap(tester, find.text('Bob'));
        expect(tacita.revised, isEmpty, reason: 'it was seen');
        expect(find.text('line 5'), findsNothing);
        final notice = find.text('A message you had read was edited');
        await tap(tester, notice);
        expect(find.text('line 5'), findsOneWidget);
        expect(notice, findsNothing);
      });

      testWidgets('shows also while the chat is open', (tester) async {
        final tacita = await start(
          tester,
          (it) => it.add('Bob', ChatState.ready, messages),
        );
        await tap(tester, find.text('Bob'));
        tacita.revised['Bob'] = const Revised(count: 2, last: 5);
        tacita.update(AppUpdate.chats);
        await settle(tester);
        final notice = find.text('2 messages you had read were edited');
        expect(notice, findsOneWidget);
        await tap(tester, find.byTooltip('Close'));
        expect(notice, findsNothing);
      });
    });

    testWidgets('is only for what has a text', (tester) async {
      await start(
        tester,
        (it) => it.add('Bob', ChatState.ready, [
          fileMessage(FileKind.document, outgoing: true, name: 'a.pdf'),
        ]),
      );
      await tap(tester, find.text('Bob'));
      await menu(tester, find.text('a.pdf'));
      await tap(tester, find.text('Edit'));
      // It can also be left without words.
      expect(find.byTooltip('Send'), findsOneWidget);
    });

    testWidgets('shows', (tester) async {
      await start(
        tester,
        (it) => it.add('Bob', ChatState.ready, [
          'x'.from(outgoing: false, edited: true, forwarded: true),
        ]),
      );
      await tap(tester, find.text('Bob'));
      expect(find.textContaining('edited · '), findsOneWidget);
      expect(find.text('Forwarded'), findsOneWidget);
    });
  });

  testWidgets('a message is forwarded to the chats that can have it', (
    tester,
  ) async {
    final tacita = await start(tester, (it) {
      it
        ..add('Bob', ChatState.ready, [
          'news'.from(outgoing: false, number: 4),
          fileMessage(FileKind.photo, once: 3),
        ])
        ..add('Carl', ChatState.ready)
        ..add('Dan', ChatState.ready)
        ..add('Eve', ChatState.closed);
    });
    await tap(tester, find.text('Bob'));
    await menu(tester, find.text('news'));
    await tap(tester, find.text('Forward'));
    expect(find.text('Eve'), findsNothing);
    final send = find.widgetWithText(FilledButton, 'Forward');
    expect(tester.widget<FilledButton>(send).onPressed, isNull);
    await tap(tester, find.text('Carl'));
    await tap(tester, find.text('Dan'));
    await tap(tester, send);
    expect(tacita.acts, ['forward 4 to Carl, Dan']);
    expect(find.text('news'), findsOneWidget);
  });

  group('mentions', () {
    test('are names after a sign', () {
      List<String> called(String text, List<String> names) => [
        for (final (:text, :calls) in findMentions(text, names))
          if (calls) text,
      ];
      expect(called('hi @Ann Lee and @Ann', ['Ann', 'Ann Lee']), [
        '@Ann Lee',
        '@Ann',
      ]);
      expect(called('hi @Ann', []), isEmpty);
      expect(called('@A.b @Axb', ['A.b']), ['@A.b']);
      expect(findMentions('', ['x']), hasLength(1));
    });

    test('begin with a sign that is not in a word', () {
      String? typed(String text) => beingCalled(
        TextEditingValue(
          text: text,
          selection: TextSelection.collapsed(offset: text.length),
        ),
      )?.typed;
      expect(typed('hi @an'), 'an');
      expect(typed('@'), '');
      expect(typed('a@b'), isNull);
      expect(typed('hi'), isNull);
      expect(typed('@a\nb'), isNull);
    });

    testWidgets('are offered in a group, with the name that all know', (
      tester,
    ) async {
      final tacita = await start(
        tester,
        (it) => it.addGroup(
          'Trip',
          groupOf(
            members: [
              member('Me', you: true),
              member('Boss', theirName: 'Robert'),
              member('Carl'),
            ],
          ),
        ),
      );
      await tap(tester, find.text('Trip'));
      await write(tester, 'hi @');
      expect(find.text('Boss'), findsOneWidget);
      expect(find.text('Me'), findsNothing);
      await write(tester, 'hi @bo');
      expect(find.text('Carl'), findsNothing);
      await tap(tester, find.text('Boss'));
      expect(written(tester), 'hi @Robert ');
      expect(find.text('Boss'), findsNothing);
      await write(tester, 'hi @Robert @c');
      await tap(tester, find.text('Carl'));
      // Whoever is no longer in the text is not called.
      await write(tester, 'hi @Robert');
      await tap(tester, find.byTooltip('Send'));
      expect(tacita.sent, ['hi @Robert']);
      expect(tacita.called, [
        ['Boss'],
      ]);
    });

    testWidgets('are told also where it is quiet', (tester) async {
      system.on = true;
      final tacita = await start(tester, (it) {
        it
          ..addGroup('Trip', groupOf(), messages: ['hi'.from(outgoing: false)])
          ..muted['Trip'] = 9999999999;
      });
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
      Future<void> arrive(int unread) async {
        tacita.unread['Trip'] = unread;
        tacita.update(AppUpdate.chats);
        await settle(tester);
      }

      await arrive(1);
      expect(system.shown, isEmpty);
      tacita.mentioned.add('Trip');
      await arrive(2);
      expect(system.shown, {'Trip': 2});
      system.shown.clear();
      await arrive(3);
      expect(system.shown, isEmpty, reason: 'told once');
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await settle(tester);
      expect(find.text('@ 3'), findsOneWidget);
    }, skip: inBrowser);
  });

  testWidgets('a chat is pinned, put away and brought back', (tester) async {
    final tacita = await start(tester, (it) {
      it
        ..add('Bob', ChatState.ready)
        ..add('Carl', ChatState.ready);
    });
    Future<void> choose(String chat, String what) async {
      await menu(tester, find.text(chat));
      await tap(tester, find.text(what));
    }

    await choose('Bob', 'Pin');
    expect(tacita.places['Bob'], Place.pinned);
    expect(find.byIcon(Icons.push_pin_outlined), findsOneWidget);
    await choose('Bob', 'Unpin');
    expect(find.byIcon(Icons.push_pin_outlined), findsNothing);
    await choose('Bob', 'Archive');
    await choose('Carl', 'Archive');
    expect(find.text('Bob'), findsNothing);
    await tap(tester, find.text('Archived'));
    expect(find.text('Carl'), findsOneWidget);
    await choose('Bob', 'Move back to the chats');
    expect(find.text('Bob'), findsNothing);
    await tap(tester, find.byType(BackButton));
    expect(find.text('Bob'), findsOneWidget);
    expect(find.text('Carl'), findsNothing);
  });

  group('searching', () {
    testWidgets('finds chats and messages without asking anyone', (
      tester,
    ) async {
      final tacita = await start(tester, (it) {
        it
          ..add('Annette', ChatState.ready)
          ..add('Bob', ChatState.ready, [
            for (var number = 300; number > 0; number--)
              (number == 5 ? 'see Annette' : 'row $number').from(
                outgoing: false,
                number: number,
              ),
          ]);
      });
      await tap(tester, find.bySemanticsLabel('Search').first);
      await write(tester, 'Annette');
      await tester.testTextInput.receiveAction(TextInputAction.search);
      await settle(tester);
      expect(tacita.searches, isEmpty);
      expect(find.widgetWithText(ListTile, 'Annette'), findsOneWidget);
      await tap(tester, find.text('see Annette'));
      // It is much above the last ones.
      for (var turn = 0; turn < 20; turn++) {
        await settle(tester);
      }
      expect(find.text('see Annette').hitTestable(), findsOneWidget);
      expect(find.text('row 6'), findsOneWidget);
    });

    testWidgets('can be in one chat', (tester) async {
      await start(tester, (it) {
        it
          ..add('Ann', ChatState.ready, ['train'.from(outgoing: true)])
          ..add('Bob', ChatState.ready, [
            'no train'.from(outgoing: false, number: 5),
          ]);
      });
      await tap(tester, find.text('Bob'));
      await tap(tester, find.byTooltip('Details'));
      await tap(tester, find.text('Search in this chat'));
      await write(tester, 'train');
      expect(find.text('no train'), findsOneWidget);
      expect(find.textContaining('You: '), findsNothing);
      await write(tester, 'plane');
      expect(find.textContaining('No message contains'), findsOneWidget);
    });
  });

  group('a copy of the chats', () {
    Future<void> open(WidgetTester tester, String what) async {
      await tap(tester, find.byTooltip('Profile'));
      final tile = find.text('Copy of the chats');
      await tap(tester, tile);
      await tap(tester, find.text(what));
    }

    testWidgets('is made, with its key shown once', (tester) async {
      final tacita = await start(
        tester,
        (it) => it.add('Bob', ChatState.ready),
      );
      await open(tester, 'Make a copy');
      await tap(tester, find.text('Photos and files too'));
      await tap(tester, find.text('Create'));
      expect(tacita.copiedFiles, isFalse);
      expect(find.text(FakeTacita.copyKey), findsOneWidget);
      expect(find.text('I have written it down'), findsNothing);
      system.saves = false;
      await tap(tester, find.text('Save the file'));
      expect(find.text('I have written it down'), findsNothing);
      system.saves = true;
      await tap(tester, find.text('Save the file'));
      expect(system.savedCopies.single, endsWith('.backup'));
      final before = system.droppedCopies;
      await tap(tester, find.text('I have written it down'));
      expect(system.droppedCopies, before + 1);
    });

    testWidgets('comes back with its key', (tester) async {
      await start(tester, (it) => it.add('Bob', ChatState.ready));
      await open(tester, 'Bring back a copy');
      await write(tester, 'WRONG');
      final restore = find.widgetWithText(FilledButton, 'Bring back a copy');
      expect(tester.widget<FilledButton>(restore).onPressed, isNull);
      await tap(tester, find.text('Choose the file'));
      await tap(tester, restore);
      expect(find.textContaining('does not open this file'), findsOneWidget);
      await write(tester, FakeTacita.copyKey);
      await tap(tester, restore);
      expect(find.text('1 chat is back'), findsOneWidget);
      expect(find.textContaining('2 chats were already here'), findsOneWidget);
      await tap(tester, find.text('Done'));
      expect(find.text('From a copy, only to read'), findsOneWidget);
      await tap(tester, find.text('Old'));
      expect(find.text('once'), findsOneWidget);
      expect(find.byType(TextField), findsNothing);
      expect(find.textContaining('comes from a copy'), findsOneWidget);
      await tap(tester, find.byTooltip('Details'));
      expect(find.text('Verified'), findsNothing);
      expect(find.text('Delete chat'), findsOneWidget);
    });
  }, skip: inBrowser);
}
