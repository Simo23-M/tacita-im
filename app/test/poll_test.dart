import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/l10n/strings.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/poll_view.dart';
import 'package:tacita/src/rust/api.dart';
import 'package:tacita/src/theme.dart';

import 'fake.dart';
import 'fake_system.dart';

/// Asking a question to a chat, and answering it.
void main() {
  const poll = Poll(
    options: [
      PollOption(text: 'Sea', count: 2, yours: true, people: ['Bob']),
      PollOption(text: 'Hills', count: 1, yours: false, people: ['Carl']),
      PollOption(text: 'Home', count: 0, yours: false, people: []),
    ],
    multiple: false,
    voters: 3,
  );
  const many = Poll(
    options: [
      PollOption(text: 'Sea', count: 2, yours: true, people: []),
      PollOption(text: 'Hills', count: 1, yours: true, people: []),
      PollOption(text: 'Home', count: 1, yours: false, people: []),
    ],
    multiple: true,
    voters: 2,
  );

  Future<FakeTacita> start(
    WidgetTester tester, {
    List<ChatMessage> messages = const [],
    ChatState state = ChatState.ready,
    Size size = const Size(400, 900),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita()..add('Bob', state, messages);
    await tester.pumpWidget(
      TacitaApp(
        open: () async => tacita.opened,
        system: FakeSystem().attach(tester),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    return tacita;
  }

  Future<void> tap(WidgetTester tester, Finder finder) async {
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.tap(finder);
    await tester.pumpAndSettle();
  }

  testWidgets('a question needs different answers', (tester) async {
    final tacita = await start(tester);
    await tap(tester, find.byTooltip('Attach'));
    await tap(tester, find.text('Poll'));
    final send = find.widgetWithText(FilledButton, 'Send');
    bool ready() => tester.widget<FilledButton>(send).onPressed != null;
    Future<void> write(int field, String text) async {
      await tester.enterText(find.byType(TextField).at(field), text);
      await tester.pumpAndSettle();
    }

    await write(0, 'Where?');
    await write(1, 'Sea');
    expect(find.byType(TextField), findsNWidgets(3));
    expect(ready(), isFalse);
    await write(2, ' Sea ');
    expect(find.byType(TextField), findsNWidgets(4), reason: 'room for more');
    expect(find.text('Two answers are the same.'), findsOneWidget);
    expect(ready(), isFalse);
    await write(2, 'Hills ');
    expect(ready(), isTrue);
    tacita.failure = Problem.storage;
    await tap(tester, send);
    expect(find.text('Hills '), findsOneWidget, reason: 'nothing is lost');
    tacita.failure = null;
    await tap(tester, find.byType(Switch));
    await tap(tester, send);
    final (question, options, multiple) = tacita.polls.single;
    expect((question, multiple), ('Where?', true));
    expect(options, ['Sea', 'Hills']);
    expect(send, findsNothing);
  });

  testWidgets('there is room for twelve answers', (tester) async {
    await start(tester, size: const Size(400, 2000));
    await tap(tester, find.byTooltip('Attach'));
    await tap(tester, find.text('Poll'));
    for (var field = 1; field <= 12; field++) {
      await tester.enterText(find.byType(TextField).at(field), '$field');
      await tester.pumpAndSettle();
    }
    expect(find.byType(TextField), findsNWidgets(13));
  });

  testWidgets('one answer takes the place of the other', (tester) async {
    final tacita = await start(
      tester,
      messages: ['Where?'.from(outgoing: false, number: 7, poll: poll)],
    );
    expect(find.text('Choose one'), findsOneWidget);
    await tap(tester, find.text('Hills'));
    await tap(tester, find.text('Sea'));
    expect(tacita.acts, ['vote 7 1', 'vote 7']);
    await tap(tester, find.text('3 people have voted'));
    expect(find.text('You, Bob'), findsOneWidget);
    expect(find.text('Carl'), findsOneWidget);
    expect(find.text('Home'), findsOneWidget, reason: 'only below');
  });

  testWidgets('many answers stay together', (tester) async {
    final tacita = await start(
      tester,
      messages: ['Where?'.from(outgoing: true, number: 7, poll: many)],
    );
    await tap(tester, find.text('Home'));
    await tap(tester, find.text('Sea'));
    expect(tacita.acts, ['vote 7 0 1 2', 'vote 7 1']);
    await tap(tester, find.text('2 people have voted'));
    // Between two people the other is known by the name of the chat.
    expect(find.text('You, Bob'), findsOneWidget);
    expect(find.text('You'), findsOneWidget);
    await tap(tester, find.text('Close'));

    final place = tester.getTopLeft(find.text('Where?')) - const Offset(4, 3);
    await tester.tapAt(place, buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    expect(find.text('Reply'), findsOneWidget);
    expect(find.text('Edit'), findsNothing);
    expect(find.text('Forward'), findsNothing);
  });

  testWidgets('a vote waits for the one before', (tester) async {
    final votes = <List<int>>[];
    final done = Completer<void>();
    await tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: Strings.localizationsDelegates,
        supportedLocales: Strings.supportedLocales,
        theme: lightTheme,
        home: Scaffold(
          body: PollView(
            many,
            other: 'Bob',
            onVote: (choices) {
              votes.add(choices);
              return done.future;
            },
          ),
        ),
      ),
    );
    await tester.tap(find.text('Home'));
    await tester.tap(find.text('Sea'));
    expect(votes, hasLength(1));
    done.complete();
    await tester.pumpAndSettle();
    await tester.tap(find.text('Sea'));
    expect(votes, hasLength(2));
  });

  testWidgets('nobody votes in a chat that is over', (tester) async {
    final tacita = await start(
      tester,
      state: ChatState.closed,
      messages: ['Where?'.from(outgoing: false, number: 7, poll: poll)],
    );
    await tap(tester, find.text('Hills'));
    expect(tacita.acts, isEmpty);
    await tap(tester, find.byType(BackButton));
    expect(find.text('Poll: Where?'), findsNothing, reason: 'it is over');
  });
}
