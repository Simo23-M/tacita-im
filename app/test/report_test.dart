import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/journal.dart';
import 'package:tacita/src/player.dart';
import 'package:tacita/src/report.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_system.dart';

/// Reporting a problem: what is written down, and what leaves the app.
void main() {
  late FakeSystem system;
  setUp(() {
    system = FakeSystem();
    journal
      ..clear()
      ..core = null;
  });

  Future<void> open(
    WidgetTester tester, {
    Size size = const Size(360, 780),
    Future<Tacita> Function()? core,
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita()..add('Bob', ChatState.ready);
    await tester.pumpWidget(
      TacitaApp(
        open: core ?? () async => tacita,
        system: system.attach(tester),
      ),
    );
    await tester.pumpAndSettle();
  }

  Future<void> press(WidgetTester tester, String text) async {
    await tester.ensureVisible(find.text(text));
    await tester.pumpAndSettle();
    await tester.tap(find.text(text));
    await tester.pumpAndSettle();
  }

  Future<void> openReport(WidgetTester tester) async {
    await tester.tap(find.byIcon(Icons.more_vert));
    await tester.pumpAndSettle();
    await press(tester, 'Report a problem');
  }

  /// What the app copies from now on.
  List<String> copies(WidgetTester tester) {
    final copied = <String>[];
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.setData') {
        copied.add((call.arguments as Map)['text'] as String);
      }
      return null;
    });
    addTearDown(
      () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
    );
    return copied;
  }

  test('the version is the right one', () {
    final pubspec = File('pubspec.yaml').readAsStringSync();
    expect(pubspec, contains('\nversion: $appVersion+'));
  });

  test('the journal keeps the kind of a problem and not its words', () {
    final stack = StackTrace.fromString(
      '#0      Foo.bar (package:flutter/src/a.dart:1:2)\n'
      '#1      Baz.<anonymous closure> (package:tacita/src/b.dart:3:4)\n',
    );
    journal
      ..note(StateError('Bob wrote: a secret'), stack)
      ..note(PlatformException(code: 'no-camera', message: 'a secret'))
      ..note(Problem.relayUnreachable)
      ..note(Problem.relayUnreachable)
      ..note(MediaProblem.badVideo);
    expect(journal.entries, [
      endsWith(' MediaProblem.badVideo'),
      endsWith(' ×2 Problem.relayUnreachable'),
      endsWith(' PlatformException no-camera'),
      endsWith(' StateError\n  package:tacita/src/b.dart:3:4'),
    ]);
    for (var number = 0; number < 50; number++) {
      journal.note(number.isEven ? Problem.storage : Problem.noFile);
    }
    expect(journal.entries, hasLength(20));
    expect(journal.entries.first, endsWith('noFile'));
  });

  test('an error that nobody caught is noted, and still told', () {
    final before = FlutterError.onError;
    var told = 0;
    FlutterError.onError = (_) => told++;
    addTearDown(() => FlutterError.onError = before);
    journal.listen();
    FlutterError.reportError(FlutterErrorDetails(exception: StateError('x')));
    expect(told, 1);
    expect(journal.entries.single, endsWith(' StateError'));
  });

  test('a report that is too long loses the oldest errors first', () {
    final details = Details(
      device: 'A phone',
      troubles: [for (var n = 0; n < 200; n++) 'trouble $n ${'x' * 90}'],
    );
    final link = reportLink('Non va\nCome mai?', details)!;
    expect('$link'.length, lessThanOrEqualTo(7000));
    expect(link.host, 'github.com');
    expect(link.path, '/Simo23-M/tacita-im/issues/new');
    expect(link.queryParameters['title'], 'Non va');
    final body = link.queryParameters['body']!;
    expect(body, startsWith('Non va\nCome mai?\n\n```\nTacita $appVersion'));
    expect(body, contains('trouble 0 '));
    expect(body, isNot(contains('trouble 199 ')));
    expect(body, endsWith('\n```'));

    final long = reportLink('🙂' * 100, null)!.queryParameters['title']!;
    expect(long, '${'🙂' * 79}…');
    expect(reportLink('🙂' * 2000, null), isNull);
  });

  testWidgets('a report is read before it is published', (tester) async {
    journal.core = () => ['panic at net/src/link.rs:1'];
    await open(tester);
    journal.note(Problem.relayBusy);
    await openReport(tester);
    expect(find.textContaining('Fake phone, Android 16'), findsOne);
    expect(find.textContaining('Problem.relayBusy'), findsOne);
    expect(find.textContaining('panic at net/src/link.rs:1'), findsOne);
    final publish = find.widgetWithText(FilledButton, 'Continue on GitHub');
    expect(tester.widget<FilledButton>(publish).onPressed, isNull);

    await tester.enterText(find.byType(TextField), 'It is slow');
    await press(tester, 'Continue on GitHub');
    final shown = tester.widget<SelectableText>(find.byType(SelectableText));
    expect(
      system.links.single.queryParameters['body'],
      'It is slow\n\n```\n${shown.textSpan!.toPlainText()}\n```',
    );

    await press(tester, 'Add technical details');
    expect(find.byType(SelectableText), findsNothing);
    await press(tester, 'Continue on GitHub');
    expect(system.links.last.queryParameters['body'], 'It is slow');
  });

  testWidgets('without a browser it is copied', (tester) async {
    system.hasBrowser = false;
    await open(tester);
    await openReport(tester);
    final copied = copies(tester);
    await tester.enterText(find.byType(TextField), 'It is slow');
    await tester.pump();
    await press(tester, 'Copy');
    expect(copied.single, startsWith('It is slow\n\n```\nTacita '));
    expect(find.text('Report copied'), findsOne);
    await press(tester, 'Continue on GitHub');
    expect(copied, hasLength(2));
    expect(find.textContaining('could not be opened'), findsOne);
  });

  testWidgets('what went wrong is in the journal', (tester) async {
    await open(tester);
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    system.calls.allowed = false;
    await tester.tap(find.byTooltip('Call'));
    await tester.pumpAndSettle();
    expect(journal.entries.first, contains('MediaProblem.noMicrophone'));
  });

  testWidgets('one can report that the chats do not open', (tester) async {
    await open(tester, core: () async => throw Problem.locked);
    await press(tester, 'Report a problem');
    expect(find.textContaining('Problem.locked'), findsOne);
    await tester.enterText(find.byType(TextField), 'It does not open');
    await press(tester, 'Continue on GitHub');
    expect(system.links, hasLength(1));
    await tester.tap(find.byType(BackButton));
    await tester.pumpAndSettle();
    expect(find.text('Try again'), findsOne);
  });

  testWidgets('nothing overflows with large texts', (tester) async {
    tester.platformDispatcher.textScaleFactorTestValue = 2;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await open(tester, size: const Size(320, 480));
    await openReport(tester);
    expect(tester.takeException(), isNull);
  });
}
