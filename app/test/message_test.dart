import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/link.dart';
import 'package:tacita/src/reactions.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_system.dart';

/// What can be done with a message that is already in a chat, and with the chat itself.
void main() {
  late FakeSystem system;
  setUp(() {
    system = FakeSystem();
    TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed);
  });

  /// Not until it settles: something may be turning without end.
  Future<void> settle(WidgetTester tester) async {
    for (var frame = 0; frame < 5; frame++) {
      await tester.pump(const Duration(milliseconds: 300));
    }
  }

  Future<FakeTacita> start(
    WidgetTester tester, {
    void Function(FakeTacita)? prepare,
    Size size = const Size(360, 780),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita();
    prepare?.call(tacita);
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

  Future<FakeTacita> talk(
    WidgetTester tester,
    List<ChatMessage> messages,
  ) async {
    final tacita = await start(
      tester,
      prepare: (it) => it.add('Bob', ChatState.ready, messages),
    );
    await tap(tester, find.text('Bob'));
    return tacita;
  }

  /// With the other button of a mouse, which works everywhere.
  Future<void> menu(WidgetTester tester, Finder finder) async {
    final place = tester.getTopLeft(finder) - const Offset(6, 4);
    await tester.tapAt(place, buttons: kSecondaryButton);
    await settle(tester);
  }

  group('deleting', () {
    testWidgets('can be for everyone, saying what it is worth', (tester) async {
      final tacita = await talk(tester, [
        'oops'.from(outgoing: true, number: 3),
        'hi'.from(outgoing: false, number: 2),
      ]);
      await menu(tester, find.text('oops'));
      await tap(tester, find.text('Delete'));
      expect(find.textContaining('a request to the other'), findsOneWidget);
      await tap(tester, find.text('Cancel'));
      expect(tacita.acts, isEmpty);
      await menu(tester, find.text('oops'));
      await tap(tester, find.text('Delete'));
      await tap(tester, find.text('Delete for everyone'));
      expect(tacita.acts, ['delete 3 everywhere']);
      expect(find.text('oops'), findsNothing);
      await menu(tester, find.text('hi'));
      await tap(tester, find.text('Delete'));
      expect(find.text('Delete for everyone'), findsNothing);
      await tap(tester, find.text('Delete for me'));
      expect(tacita.acts.last, 'delete 2');
    });

    testWidgets('is simpler before a message has left', (tester) async {
      final tacita = await talk(tester, [
        'draft'.from(outgoing: true, waiting: true, number: 3),
      ]);
      await menu(tester, find.text('draft'));
      await tap(tester, find.text('Delete'));
      expect(find.text('Delete for me'), findsNothing);
      await tap(tester, find.text('Delete'));
      expect(tacita.acts, ['delete 3 everywhere']);
    });

    testWidgets('leaves a trace', (tester) async {
      await talk(tester, [''.from(outgoing: false, number: 3, deleted: true)]);
      expect(find.text('Message deleted'), findsOneWidget);
    });

    testWidgets('is only here when the chat is closed', (tester) async {
      final tacita = await start(
        tester,
        prepare: (it) => it.add('Bob', ChatState.closed, [
          'oops'.from(outgoing: true, number: 3),
        ]),
      );
      await tap(tester, find.text('Bob'));
      await menu(tester, find.text('oops'));
      expect(find.text('Reply'), findsNothing);
      expect(find.text('👍'), findsNothing);
      await tap(tester, find.text('Delete'));
      expect(find.text('Delete for everyone'), findsNothing);
      await tap(tester, find.text('Delete for me'));
      expect(tacita.acts, ['delete 3']);
    });
  });

  group('reacting', () {
    const thumbs = Reaction(emoji: '👍', count: 2, yours: true, people: []);
    const heart = Reaction(emoji: '❤️', count: 1, yours: false, people: []);

    testWidgets('is done from the menu', (tester) async {
      final tacita = await talk(tester, [
        'party'.from(outgoing: false, number: 4),
      ]);
      await menu(tester, find.text('party'));
      await tap(tester, find.text('👍'));
      expect(tacita.acts, ['react 4 👍']);
      await menu(tester, find.text('party'));
      await tap(tester, find.byTooltip('Other emoji'));
      await tap(tester, find.text('🎉'));
      expect(tacita.acts.last, 'react 4 🎉');
    });

    testWidgets('is seen, and taken off with a touch', (tester) async {
      final tacita = await talk(tester, [
        'party'.from(outgoing: false, number: 4, reactions: [thumbs, heart]),
      ]);
      expect(find.byType(ReactionsView), findsOneWidget);
      expect(find.bySemanticsLabel('👍 from You, Bob'), findsOneWidget);
      expect(find.bySemanticsLabel('❤️ from Bob'), findsOneWidget);
      await tap(tester, find.text('👍 2'));
      await tap(tester, find.text('❤️'));
      expect(tacita.acts, ['react 4', 'react 4 ❤️']);
    });

    testWidgets('is not possible to what the others do not know', (
      tester,
    ) async {
      await talk(tester, ['old'.from(outgoing: false)]);
      await menu(tester, find.text('old'));
      expect(find.text('👍'), findsNothing);
      expect(find.text('Reply'), findsNothing);
      expect(find.text('Copy'), findsOneWidget);
    });
  });

  testWidgets('a quote leads to its message, however far', (tester) async {
    await talk(tester, [
      'Yes'.from(
        outgoing: true,
        number: 400,
        quote: const Quote(
          number: 5,
          outgoing: false,
          text: 'Lunch?',
          once: false,
        ),
      ),
      for (var number = 399; number > 0; number--)
        (number == 5
                ? 'Lunch, all of us?'
                : 'line $number\n' * (number % 4 + 1))
            .from(outgoing: number.isEven, number: number),
    ]);
    expect(find.text('Lunch, all of us?'), findsNothing);
    await tester.tap(find.text('Lunch?'));
    // One screen for each frame.
    for (var frame = 0; frame < 120; frame++) {
      await tester.pump(const Duration(milliseconds: 16));
    }
    await settle(tester);
    final place = tester.getCenter(find.text('Lunch, all of us?'));
    expect(place.dy, inInclusiveRange(100, 680));
  });

  group('links', () {
    test('are found where people write them', () {
      List<String> links(String text) => [
        for (final part in findLinks(text))
          if (part.link case final link?) '$link',
      ];
      expect(links('see https://a.example/b?c=d#e.'), [
        'https://a.example/b?c=d#e',
      ]);
      expect(links('(HTTP://A.example) and www.b.example, ok'), [
        'http://a.example',
        'https://www.b.example',
      ]);
      expect(links('https://a.example/x_(y) https://a.example/z)'), [
        'https://a.example/x_(y)',
        'https://a.example/z',
      ]);
      for (final text in [
        'none',
        '',
        'http://',
        'https://localhost',
        'javascript:alert(1)',
        'file:///etc/passwd',
        'https://bank.example@evil.example',
        // A letter of another alphabet that looks like an `a`.
        'https://b\u0430nk.example',
        'awww.a.example',
        'www.',
      ]) {
        expect(links(text), isEmpty, reason: text);
      }
    });

    test('leave the text as it is', () {
      for (final text in ['', 'a', 'a https://b.example, c', 'www.a.example']) {
        expect(findLinks(text).map((part) => part.text).join(), text);
      }
    });

    testWidgets('are opened only after seeing where they lead', (tester) async {
      await talk(tester, [
        'https://a.example/page'.from(outgoing: false, number: 1),
      ]);
      Future<void> touch() async {
        final text = find.text('https://a.example/page', findRichText: true);
        await tester.tapAt(tester.getTopLeft(text) + const Offset(12, 12));
        await settle(tester);
      }

      await touch();
      expect(find.text('a.example'), findsOneWidget);
      expect(find.textContaining('your IP address'), findsOneWidget);
      expect(system.links, isEmpty);
      await tap(tester, find.text('Open'));
      expect(system.links, [Uri.parse('https://a.example/page')]);
      system.hasBrowser = false;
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
      await touch();
      await tap(tester, find.text('Open'));
      expect(find.textContaining('could not be opened'), findsOneWidget);
      expect(copied, 'https://a.example/page');
    });
  });

  group('muting', () {
    testWidgets('is seen, and can be undone', (tester) async {
      final tacita = await talk(tester, []);
      await tap(tester, find.byTooltip('Details'));
      await tap(tester, find.text('Mute notifications'));
      await tap(tester, find.text('For 8 hours'));
      final hours = DateTime.fromMillisecondsSinceEpoch(
        tacita.muted['Bob']! * 1000,
      ).difference(DateTime.now()).inMinutes;
      expect(hours, inInclusiveRange(8 * 60 - 2, 8 * 60));
      expect(find.textContaining('Muted until'), findsOneWidget);
      await tap(tester, find.text('Mute notifications'));
      await tap(tester, find.text('Always'));
      expect(find.text('Always'), findsOneWidget);
      await tap(tester, find.text('Mute notifications'));
      await tap(tester, find.text('Notifications on'));
      expect(tacita.muted, isEmpty);
    });

    testWidgets('keeps quiet, except for missed calls', (tester) async {
      final tacita = await start(
        tester,
        prepare: (it) {
          system.on = true;
          it
            ..add('Bob', ChatState.ready, ['hi'.from(outgoing: false)])
            ..add('Ann', ChatState.ready, ['hi'.from(outgoing: false)])
            ..add('Dan', ChatState.ready, ['hi'.from(outgoing: false)]);
          it.muted['Bob'] = 4000000000;
          // It is over.
          it.muted['Dan'] = 1000000000;
        },
      );
      expect(find.bySemanticsLabel(RegExp('Muted')), findsOneWidget);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
      tacita.unread.addAll({'Bob': 1, 'Ann': 1, 'Dan': 1});
      tacita.update(AppUpdate.chats);
      await tester.pump(const Duration(seconds: 1));
      expect(system.shown.keys, unorderedEquals(['Ann', 'Dan']));
      tacita.messageLists['Bob']!.insert(
        0,
        pastCall(CallOutcome.unanswered, outgoing: false),
      );
      tacita.unread['Bob'] = 2;
      tacita.update(AppUpdate.chats);
      await tester.pump(const Duration(seconds: 1));
      expect(system.shown['Bob'], 2);
    }, skip: inBrowser);
  });

  group('messages that disappear', () {
    testWidgets('are chosen for a chat', (tester) async {
      final tacita = await talk(tester, [
        event(GroupEventKind.timed, sent: false, lasting: 3600),
        event(GroupEventKind.timed, sent: true),
        'hi'.from(outgoing: false, lasting: 60),
      ]);
      expect(
        find.text('Bob made the next messages disappear after 1 hour'),
        findsOneWidget,
      );
      expect(find.text('You made the next messages stay'), findsOneWidget);
      expect(
        find.bySemanticsLabel(RegExp('Disappears 1 minute after')),
        findsOneWidget,
      );
      await tap(tester, find.byTooltip('Details'));
      await tap(tester, find.text('Messages that disappear'));
      await tap(tester, find.text('1 week'));
      expect(tacita.lasting, {'Bob': 604800});
      expect(find.text('1 week'), findsOneWidget);
    });

    testWidgets('are for administrators in a group', (tester) async {
      final tacita = await start(
        tester,
        prepare: (it) => it.addGroup('Trip', groupOf()),
      );
      await tap(tester, find.text('Trip'));
      await tap(tester, find.byTooltip('Details'));
      await tap(tester, find.text('Messages that disappear'));
      expect(find.text('1 week'), findsNothing);
      expect(tacita.lasting, isEmpty);
    });
  });

  group('a document', () {
    testWidgets('is sent as it is', (tester) async {
      final tacita = await talk(tester, []);
      system.file = {
        'name': 'report.pdf',
        'data': Uint8List.fromList([1, 2, 3]),
      };
      await tap(tester, find.byTooltip('Attach'));
      await tap(tester, find.text('File'));
      expect(find.text('report.pdf'), findsOneWidget);
      expect(find.textContaining('author, dates'), findsOneWidget);
      await tap(tester, find.byTooltip('Send'));
      final (draft, _) = tacita.sentFiles.single;
      expect((draft.name, draft.data.length), ('report.pdf', 3));
      system.file = {'name': 'empty', 'data': Uint8List(0)};
      await tap(tester, find.byTooltip('Attach'));
      await tap(tester, find.text('File').last);
      expect(find.textContaining('empty or cannot'), findsOneWidget);
    });

    testWidgets('is saved after a warning, and never opened', (tester) async {
      await talk(tester, [
        fileMessage(FileKind.document, name: 'invoice.pdf.exe', message: 9),
      ]);
      expect(find.textContaining('EXE'), findsOneWidget);
      await tap(tester, find.text('invoice.pdf.exe'));
      expect(find.textContaining('does not open files'), findsOneWidget);
      expect(system.saved, isEmpty);
      await tap(tester, find.text('Save'));
      expect(system.saved.keys, ['invoice.pdf.exe']);
    });
  });

  testWidgets('an invite used by someone else is not taken for a contact', (
    tester,
  ) async {
    final tacita = await start(
      tester,
      prepare: (it) => it
        ..add('Bob', ChatState.ready)
        ..unanswered.add('Bob'),
    );
    expect(find.text('Waiting for an answer'), findsOneWidget);
    await tap(tester, find.text('Bob'));
    expect(find.text('You are connected'), findsNothing);
    expect(find.textContaining('already been used'), findsOneWidget);
    await tester.enterText(find.byType(TextField), 'Hello?');
    await tester.pump();
    await tap(tester, find.byTooltip('Send'));
    expect(find.textContaining('already been used'), findsOneWidget);
    tacita.unanswered.clear();
    tacita.update(AppUpdate.chats);
    await settle(tester);
    expect(find.textContaining('already been used'), findsNothing);
  });
}
