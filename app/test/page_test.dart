import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:tacita/src/browser/page_app.dart';
import 'package:tacita/src/browser/page_link.dart';
import 'package:tacita/src/browser/wire.dart';
import 'package:tacita/src/qr_view.dart';
import 'package:tacita/src/rust/api.dart';

/// Without encryption: the first byte says what a packet brings.
class _Channel implements Channel {
  @override
  String get code => 'TACITA-WEB:PAGE';

  @override
  (int, Uint8List) get squares => (2, Uint8List.fromList([1, 0, 0, 1]));

  @override
  String get room => 'room';

  @override
  Uint8List enter() => Uint8List.fromList([9]);

  @override
  (Brought, Uint8List) receive(Uint8List packet) => (
    // Anything else is broken.
    Brought.values[packet.first],
    Uint8List.sublistView(packet, 1),
  );

  @override
  List<Uint8List> seal(Uint8List message) => [message];
}

class _Line implements Line {
  final _packets = StreamController<Uint8List>();
  final _ready = Completer<void>();
  final sent = <Uint8List>[];
  bool closed = false;

  @override
  Stream<Uint8List> get packets => _packets.stream;

  @override
  Future<void> get ready => _ready.future;

  @override
  void send(Uint8List packet) => sent.add(packet);

  @override
  void close() => closed = true;

  void begin() => _ready.complete();

  void bring(Brought brought, [List<int> bytes = const []]) =>
      _packets.add(Uint8List.fromList([brought.index, ...bytes]));

  void greet([int version = wireVersion]) =>
      bring(Brought.message, pack([Say.hello, version, AppUpdate.online]));

  void fail() => unawaited(_packets.close());
}

void main() {
  final lines = <_Line>[];
  var refusals = 0;

  PageLink start() => PageLink(
    open: () async => refusals-- > 0 ? throw StateError('no') : _Channel(),
    connect: (room) {
      expect(room, 'room');
      lines.add(_Line());
      return lines.last;
    },
  );

  setUp(() {
    lines.clear();
    refusals = 0;
  });

  Future<void> show(WidgetTester tester) async {
    addTearDown(() => tester.pumpWidget(const SizedBox()));
    await tester.pumpWidget(PageApp(start: start));
    await tester.pump();
    await tester.pump();
  }

  /// The names of what was asked on a line.
  List<Object?> asked(_Line line) =>
      [
            for (final packet in line.sent)
              if (packet.length > 1) (unpack(packet)..next<Object?>()),
          ]
          .map(
            (fields) =>
                (fields
                      ..integer()
                      ..integer())
                    .next<Object?>(),
          )
          .toList();

  testWidgets('from the code to the chats, and to the end', (tester) async {
    await show(tester);
    expect(find.byType(QrView), findsNothing, reason: 'not connected yet');
    lines.single.begin();
    await tester.pumpAndSettle();
    expect(find.byType(QrView), findsOneWidget);
    expect(lines.single.sent.single, [9]);
    lines.single.bring(Brought.reply, [5]);
    lines.single.bring(Brought.linked, [6]);
    await tester.pumpAndSettle();
    expect(lines.single.sent.skip(1), [
      [5],
      [6],
    ]);
    expect(find.byType(QrView), findsOneWidget, reason: 'not greeted yet');

    lines.single.greet();
    await tester.pump();
    await tester.pump();
    expect(find.byType(QrView), findsNothing);
    expect(asked(lines.single), contains('chats'));
    lines.single.bring(Brought.message, pack([Say.bye]));
    await tester.pumpAndSettle();
    expect(find.text('Disconnected'), findsOneWidget);
    expect(lines.single.closed, isTrue);
    await tester.pump(const Duration(minutes: 2));
    expect(lines, hasLength(1), reason: 'it is over');

    await tester.tap(find.text('Show a new code'));
    await tester.pump();
    await tester.pump();
    expect(lines, hasLength(2));
  });

  testWidgets('it comes back by itself', (tester) async {
    await show(tester);
    lines.last
      ..begin()
      ..greet();
    await tester.pump();
    await tester.pump();
    lines.last.fail();
    await tester.pump();
    await tester.pump();
    expect(lines, hasLength(1));
    // What is asked meanwhile waits.
    await tester.pump(const Duration(seconds: 1));
    expect(lines, hasLength(2));
    // The relay is still missing: it insists less and less.
    lines.last.fail();
    await tester.pump(const Duration(milliseconds: 1500));
    expect(lines, hasLength(2));
    await tester.pump(const Duration(milliseconds: 500));
    expect(lines, hasLength(3));
    lines.last.begin();
    await tester.pump();
    expect(asked(lines.last), isEmpty);
    lines.last.greet();
    await tester.pump();
    expect(asked(lines.last), contains('chats'));
  });

  testWidgets('a dead connection is noticed', (tester) async {
    await show(tester);
    lines.last
      ..begin()
      ..greet();
    await tester.pump();
    await tester.pump(const Duration(seconds: 20));
    expect(asked(lines.last), contains('here'));
    await tester.pump(const Duration(seconds: 10));
    expect(lines.single.closed, isTrue);
    await tester.pump(const Duration(seconds: 1));
    expect(lines, hasLength(2));
  });

  testWidgets('what is broken begins again', (tester) async {
    await show(tester);
    lines.last.begin();
    await tester.pump();
    lines.last._packets.add(Uint8List.fromList([200]));
    await tester.pump();
    expect(lines.last.sent, [
      [9],
      [9],
    ]);
  });

  testWidgets('without a relay it says so and insists', (tester) async {
    refusals = 1;
    await show(tester);
    expect(find.text('The relay does not answer.'), findsOneWidget);
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
    expect(lines, hasLength(1));
  });

  testWidgets('another version is explained', (tester) async {
    await show(tester);
    lines.last
      ..begin()
      ..greet(wireVersion + 1);
    await tester.pumpAndSettle();
    expect(find.textContaining('different versions'), findsOneWidget);
    expect(lines.last.closed, isTrue);
  });
}
