import 'dart:convert';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/browser/host.dart';
import 'package:tacita/src/browser/remote.dart';
import 'package:tacita/src/browser/wire.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_system.dart';

/// Two pixels, a red one and one that is half transparent.
final _png = base64Decode(
  'iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADklEQVR4nGP4z8AAQg0AD3oDfnfpf5cAAAAASUVORK5CYII=',
);

/// Two frames, black and white.
final _gif = base64Decode(
  'R0lGODlhAQABAPAAAAAAAP///yH/C05FVFNDQVBFMi4wAwEAAAAh+QQECgAAACwAAAAAAQABAAACAkQBACH5BAQKAAAALAAAAAABAAEAAAICTAEAOw==',
);

void main() {
  test('everything arrives as it was', () {
    final company = const Company(domain: 'example.com', proven: true);
    final file = ChatFile(
      message: 5000000000,
      kind: FileKind.videoNote,
      format: FileFormat.m4A,
      state: FileState.fetching,
      progress: 1,
      width: 1,
      height: 2,
      duration: 3,
      size: 4,
      preview: Uint8List.fromList([1, 2, 3]),
      once: 10,
      name: 'a.pdf',
    );
    final message = ChatMessage(
      number: 5000000001,
      known: true,
      deleted: true,
      edited: true,
      editableUntil: 5000000003,
      forwarded: true,
      mentions: const ['Dan', 'Eve'],
      mentionsYou: true,
      poll: const Poll(
        options: [
          PollOption(text: 'a', count: 3, yours: true, people: ['Dan']),
        ],
        multiple: true,
        voters: 4,
      ),
      lasting: 60,
      reactions: const [
        Reaction(emoji: '👍', count: 2, yours: true, people: ['Bob']),
      ],
      quote: const Quote(
        number: 9,
        author: 'Dan',
        outgoing: true,
        text: 'q',
        file: FileKind.video,
        once: true,
      ),
      spent: true,
      later: true,
      arrived: true,
      text: 'è 🙂',
      author: 'Bob',
      event: const GroupEvent(
        kind: GroupEventKind.appointed,
        person: 'Carol',
        aboutYou: true,
        name: 'x',
        lasting: 61,
      ),
      invite: const GroupInvite(group: 'g', name: 'n', open: true),
      file: file,
      call: const PastCall(outcome: CallOutcome.busy, talked: 6),
      groupCall: const PastGroupCall(over: true, talked: 7),
      outgoing: true,
      waiting: false,
      time: -8,
    );
    final values = [
      company,
      message,
      ChatSummary(
        id: 'a',
        group: true,
        name: 'b',
        theirName: 'c',
        yourName: 'd',
        verified: true,
        company: company,
        state: ChatState.closed,
        blocked: true,
        mustWait: true,
        picture: 'tag',
        unread: 9,
        answered: true,
        mutedUntil: 5000000002,
        lasting: 62,
        place: Place.archived,
        mentioned: true,
        revised: const Revised(count: 3, last: 5000000004),
        restored: true,
        last: message,
      ),
      FoundMessage(chat: 'c', message: message),
      const CodeInfo(host: 'h', kind: CodeKind.publicId),
      const ContactRequest(id: 1, name: 'n', text: 't', time: 2, seen: true),
      const DnsRecord(name: 'n', value: 'v'),
      const KnownRelay(address: 'k@h', host: 'h', chats: 2, global: true),
      Profile(name: 'n', picture: Uint8List.fromList([4]), receipts: true),
      Draft(
        kind: FileKind.sticker,
        format: FileFormat.webp,
        width: 1,
        height: 2,
        duration: 3,
        reduced: true,
        name: 'b',
        preview: Uint8List(1),
        data: Uint8List(70000),
      ),
      groupOf(
        members: [member('A', admin: true, theirName: 'a', known: false)],
        invited: const [GroupGuest(chat: 'c', name: 'n')],
        contacts: const [GroupGuest(chat: 'd', name: 'm')],
        open: true,
        changing: true,
      ),
      QrCode(size: 2, border: 4, squares: Uint8List.fromList([1, 0, 0, 1])),
      const SafetyCodes(yours: 'y', theirs: 't', devices: 2),
      const NicknameInfo(name: 'n', host: 'h', here: true, lost: false),
      const SearchResult(
        name: 'n',
        found: [FoundPerson(host: 'h', code: 'c', own: false, chat: 'd')],
        silent: [SilentRelay(host: 'i', problem: Problem.oldRelay)],
      ),
      const Sticker(id: 1, width: 2, height: 3),
      null,
      true,
      'text',
      ['a', 'b'],
      _png,
    ];
    final arrived = unpack(pack(values));
    final again = [for (final _ in values) arrived.next<Object?>()];
    for (final (index, value) in values.indexed) {
      if (value is List) continue;
      expect(again[index].runtimeType, value.runtimeType);
    }
    // Lists of bytes are equal only if they are the same one.
    expect(pack(again), pack(values));
    final read = again[1]! as ChatMessage;
    expect((read.text, read.time, read.call), ('è 🙂', -8, message.call));
    expect(read.file!.message, 5000000000);
    expect(read.file!.preview, [1, 2, 3]);
    expect((read.number, read.quote), (message.number, message.quote));
    expect(read.reactions.single.people, ['Bob']);
    expect((read.known, read.deleted), (true, true));
    expect((read.spent, read.later, read.arrived), (true, true, true));
    expect((again[2]! as ChatSummary).company, company);
    expect((again[2]! as ChatSummary).mutedUntil, 5000000002);
    expect(again.whereType<GroupInfo>().single.members.single.theirName, 'a');
  });

  test('what is not a message is refused', () {
    for (final bytes in [
      <int>[],
      [200],
      [12, 5],
      utf8.encode('hello'),
    ]) {
      expect(() => unpack(Uint8List.fromList(bytes)), throwsA(anything));
    }
    expect(() => pack([Object()]), throwsArgumentError);
  });

  group('a page', () {
    late FakeTacita tacita;
    late BrowserHost host;
    late RemoteTacita remote;

    /// What is on its way to each.
    final toHost = <Uint8List>[];
    final toPage = <Uint8List>[];
    var changes = 0;
    var ends = 0;

    setUp(() {
      TestWidgetsFlutterBinding.ensureInitialized();
      tacita = FakeTacita()
        ..add('Bob', ChatState.ready, ['hello'.from(outgoing: false)]);
      toHost.clear();
      toPage.clear();
      changes = ends = 0;
      host = BrowserHost(
        tacita,
        send: toPage.add,
        onChanged: () => changes++,
        onBye: () => ends++,
      );
      remote = RemoteTacita(toHost.add, onBye: () => ends++);
    });

    Future<void> answer() async {
      for (final message in toHost.toList()) {
        await host.receive(message);
      }
      toHost.clear();
    }

    void deliver() {
      toPage.toList().forEach(remote.receive);
      toPage.clear();
    }

    test('sends a message once, whatever happens to the connection', () async {
      final sent = remote.send(chat: 'Bob', mentions: const [], text: 'one');
      expect(toHost, isEmpty, reason: 'not linked yet');
      host.greet(AppUpdate.online);
      deliver();
      expect(toHost, hasLength(1));
      await answer();
      // The answer is lost.
      toPage.clear();
      remote.lost();
      final other = remote.messages(chat: 'Bob', limit: 10);
      expect(toHost, isEmpty);
      host.greet(AppUpdate.online);
      deliver();
      expect(toHost, hasLength(2));
      await answer();
      deliver();
      await sent;
      expect(
        [for (final message in await other) message.text],
        ['one', 'hello'],
      );
      expect(tacita.sent, ['one']);
      expect(changes, 1);

      // Now the device can forget it, and the same number would be something new.
      final again = pack([
        Say.ask,
        0,
        0,
        'send',
        ['Bob', 'two', null, <String>[]],
      ]);
      await host.receive(again);
      expect(tacita.sent, ['one']);
      final last = remote.profile();
      await answer();
      deliver();
      await last;
      await host.receive(again);
      expect(tacita.sent, ['one', 'two']);
    });

    test('is told what changes', () async {
      final updates = <AppUpdate>[];
      remote.updates().listen(updates.add);
      host
        ..greet(AppUpdate.offline)
        ..tell(AppUpdate.online);
      deliver();
      await pumpEventQueue();
      expect(updates, [AppUpdate.offline, AppUpdate.chats, AppUpdate.online]);
    });

    test('learns what went wrong', () async {
      host.greet(AppUpdate.online);
      deliver();
      final wrong = remote.readCode(text: 'nonsense');
      final broken = remote.group(group: 'nobody');
      expect(wrong, throwsA(Problem.invalidInvite));
      expect(broken, throwsStateError);
      await answer();
      deliver();
      await pumpEventQueue();
      expect(changes, 0);
    });

    test('can do only what is allowed', () async {
      for (final method in [
        'startCall',
        'linkBrowser',
        'tellBrowser',
        'setIdle',
        'dispose',
        'nonsense',
      ]) {
        await host.receive(pack([Say.ask, 1, 1, method, <Object?>[]]));
        final fields = unpack(toPage.single);
        expect(fields.next<String>(), Say.problem);
        toPage.clear();
        await host.receive(pack([Say.ask, 2, 2, 'publicId', <Object?>[]]));
        toPage.clear();
      }
      expect(tacita.callChanges, isEmpty);
      // Nonsense has no answer, and does no harm.
      await host.receive(Uint8List.fromList([1, 2, 3]));
      await host.receive(pack(['ask']));
      expect(toPage, isEmpty);
      expect(remote.startCall(chat: 'Bob', video: false), throwsA(anything));
    });

    test('must be of the same version', () {
      final hello = pack([Say.hello, wireVersion + 1, AppUpdate.online]);
      expect(() => remote.receive(hello), throwsA(isA<OtherVersion>()));
    });

    test('says goodbye, or is told', () async {
      host.bye();
      deliver();
      expect((ends, remote.linked), (1, false));
      host.greet(AppUpdate.online);
      deliver();
      expect(remote.linked, isTrue);
      remote.bye();
      await answer();
      expect((ends, remote.linked), (3, false), reason: 'here and there');
    });

    testWidgets('reads pictures by itself', (tester) async {
      await tester.runAsync(() async {
        final picture = await remote.preview(data: _png, side: 10);
        expect((picture.width, picture.height), (2, 1));
        expect(picture.pixels, hasLength(8));
        final small = await remote.preview(data: _png, side: 1);
        expect((small.width, small.height), (1, 1));
        expect(await remote.previewAnimation(data: _png, side: 10), isNull);
        final moving = await remote.previewAnimation(data: _gif, side: 10);
        final frames = [await moving!.advance(), await moving.advance()];
        expect(frames.first.duration, 100);
        expect(frames.first.picture.pixels, isNot(frames.last.picture.pixels));
        moving.dispose();
        await expectLater(
          remote.preview(data: [1, 2], side: 10),
          throwsA(Problem.badPicture),
        );
      });
    });
  });

  group('on the device', () {
    Future<FakeTacita> start(WidgetTester tester, [FakeSystem? system]) async {
      tester.view.physicalSize = const Size(360, 780);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      final tacita = FakeTacita()..add('Bob', ChatState.ready);
      await tester.pumpWidget(
        TacitaApp(
          open: () async => tacita,
          system: (system ?? FakeSystem()).attach(tester),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byTooltip('More'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Use in a browser'));
      await tester.pumpAndSettle();
      return tacita;
    }

    Future<void> enter(WidgetTester tester, String code) async {
      await tester.enterText(find.byType(TextField), code);
      await tester.ensureVisible(find.text('Connect'));
      await tester.tap(find.text('Connect'));
      await tester.pumpAndSettle();
    }

    Future<void> link(WidgetTester tester) async {
      await enter(tester, FakeTacita.goodPage);
      expect(find.textContaining('relay.example'), findsOneWidget);
      await tester.tap(find.text('Connect').last);
      await tester.pumpAndSettle();
    }

    testWidgets('a page is linked and disconnected', (tester) async {
      final tacita = await start(tester);
      await enter(tester, 'nonsense');
      expect(find.textContaining('not the code of a Tacita'), findsOneWidget);
      await enter(tester, 'TACITA-WEB:OTHER');
      expect(find.textContaining('a relay that you do not'), findsOneWidget);
      // One can have second thoughts.
      await enter(tester, FakeTacita.goodPage);
      expect(find.textContaining('it is a trick'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(tacita.page, isNull);

      await link(tester);
      expect(tacita.page, FakeTacita.goodPage);
      expect(find.text('Looking for the page…'), findsOneWidget);
      expect(tacita.toldPage, isEmpty);
      tacita.pageSays(BrowserNews.linked);
      await tester.pumpAndSettle();
      expect(find.text('Connected'), findsOneWidget);
      expect(find.textContaining('may stop answering'), findsOneWidget);
      expect(unpack(tacita.toldPage.single).next<String>(), Say.hello);

      // It asks something, and changes something.
      tacita
        ..toldPage.clear()
        ..pageSays(
          BrowserNews.message,
          message: pack([
            Say.ask,
            0,
            0,
            'send',
            ['Bob', 'from the page', null, <String>[]],
          ]),
        );
      await tester.pumpAndSettle();
      expect(tacita.sent, ['from the page']);
      String kind(Uint8List message) => unpack(message).next();
      expect(tacita.toldPage.map(kind), containsAll([Say.answer, Say.update]));
      tacita.pageSays(BrowserNews.away);
      await tester.pumpAndSettle();
      expect(find.text('The page cannot be reached'), findsOneWidget);

      // The list of chats says it too, and what they say is up to date.
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(find.textContaining('from the page'), findsOneWidget);
      await tester.tap(find.byTooltip('A browser shows your chats'));
      await tester.pumpAndSettle();
      tacita.toldPage.clear();
      await tester.tap(find.text('Disconnect'));
      await tester.pumpAndSettle();
      expect(tacita.page, isNull);
      expect(kind(tacita.toldPage.single), Say.bye);
      expect(find.text('Connect'), findsOneWidget);
      await tester.pageBack();
      await tester.pumpAndSettle();
      expect(find.byTooltip('A browser shows your chats'), findsNothing);
    });

    testWidgets('it does not rest while a page is linked', (tester) async {
      final tacita = await start(tester);
      await link(tester);
      tacita.pageSays(BrowserNews.linked);
      await tester.pumpAndSettle();
      for (final state in [
        AppLifecycleState.inactive,
        AppLifecycleState.hidden,
        AppLifecycleState.paused,
      ]) {
        tester.binding.handleAppLifecycleStateChanged(state);
      }
      await tester.pumpAndSettle();
      expect(tacita.idle, isFalse);
      tacita.pageSays(BrowserNews.away);
      await tester.pumpAndSettle();
      expect(tacita.idle, isTrue);
    });

    testWidgets('every ending is explained', (tester) async {
      final tacita = await start(tester, FakeSystem()..on = true);
      for (final (news, problem, text) in [
        (BrowserNews.gone, null, 'The page was not there any more.'),
        (BrowserNews.expired, null, 'Twelve hours have passed'),
        (BrowserNews.failed, Problem.oldRelay, 'This relay must be updated'),
        (BrowserNews.failed, Problem.relayUnreachable, 'relay'),
      ]) {
        await link(tester);
        expect(find.textContaining('may stop answering'), findsNothing);
        tacita.pageSays(news, problem: problem);
        await tester.pumpAndSettle();
        expect(find.textContaining(text), findsWidgets, reason: '$news');
        expect(find.text('Connect'), findsOneWidget);
        expect(tacita.page, isNull);
      }
      // The page itself says that it is over.
      await link(tester);
      tacita
        ..pageSays(BrowserNews.linked)
        ..pageSays(BrowserNews.message, message: pack([Say.bye]));
      await tester.pumpAndSettle();
      expect(tacita.page, isNull);
      expect(find.text('Connect'), findsOneWidget);
    });
  });
}
