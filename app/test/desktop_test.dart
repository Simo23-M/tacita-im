import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/layout.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_system.dart';

/// What is different on a computer. The rest is in `app_test.dart`.
void main() {
  const wide = Size(1000, 700);
  const narrow = Size(400, 700);
  final linux = TargetPlatformVariant.only(TargetPlatform.linux);

  Future<FakeTacita> start(
    WidgetTester tester,
    FakeSystem? system, {
    Size size = wide,
    List<String> chats = const ['Bob', 'Marta'],
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita();
    for (final chat in chats) {
      tacita.add(chat, ChatState.ready);
    }
    await tester.pumpWidget(
      TacitaApp(
        open: () async => tacita.opened,
        system: system?.attach(tester),
      ),
    );
    await tester.pumpAndSettle();
    return tacita;
  }

  void receive(FakeTacita tacita, String chat, String text) {
    tacita.messageLists[chat]!.insert(0, text.from(outgoing: false));
    tacita.unread.update(chat, (count) => count + 1, ifAbsent: () => 1);
    tacita.update(AppUpdate.chats);
  }

  Future<void> become(WidgetTester tester, AppLifecycleState state) async {
    tester.binding.handleAppLifecycleStateChanged(state);
    await tester.pumpAndSettle();
  }

  bool isSelected(WidgetTester tester, String chat) => tester
      .widgetList<ListTile>(find.widgetWithText(ListTile, chat))
      .single
      .selected;

  setUp(() {
    final binding = TestWidgetsFlutterBinding.ensureInitialized();
    binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
  });

  testWidgets('requests in a window behind others stay new', variant: linux, (
    tester,
  ) async {
    final system = FakeSystem();
    final tacita = await start(tester, system);
    tacita.addRequest(1, 'Carla', 'hi');
    tacita.update(AppUpdate.chats);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Requests'));
    await tester.pumpAndSettle();
    await become(tester, AppLifecycleState.inactive);
    tacita.addRequest(2, 'Dan', 'hey');
    tacita.update(AppUpdate.chats);
    await tester.pumpAndSettle();
    expect(system.shown, {'requests': 1});
    await become(tester, AppLifecycleState.resumed);
    expect(system.shown, isEmpty);
    expect(tacita.requestList.every((it) => it.seen), isTrue);
  });

  testWidgets('chats open beside the list', variant: linux, (tester) async {
    await start(tester, FakeSystem());
    expect(find.text('Choose a chat'), findsOneWidget);
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    expect(find.text('Bob'), findsNWidgets(2), reason: 'in the list and above');
    expect(isSelected(tester, 'Bob'), isTrue);
    expect(isSelected(tester, 'Marta'), isFalse);
    expect(find.byType(BackButton), findsNothing);

    // Still the same chat behind its details.
    await tester.tap(find.byTooltip('Details'));
    await tester.pumpAndSettle();
    expect(isSelected(tester, 'Bob'), isTrue);
    expect(find.byType(BackButton), findsOneWidget);

    // Another one takes the place of both.
    await tester.tap(find.text('Marta'));
    await tester.pumpAndSettle();
    expect(isSelected(tester, 'Marta'), isTrue);
    expect(isSelected(tester, 'Bob'), isFalse);
    expect(find.byType(BackButton), findsNothing);
  });

  testWidgets('screen readers find both sides', variant: linux, (tester) async {
    final handle = tester.ensureSemantics();
    await start(tester, null);
    expect(find.semantics.byLabel(RegExp('Bob')), findsOne);
    expect(find.semantics.byLabel('Choose a chat'), findsOne);
    handle.dispose();
  });

  testWidgets('without chats there is no list', variant: linux, (tester) async {
    await start(tester, FakeSystem(), chats: []);
    expect(find.text('No chats yet'), findsOneWidget);
    expect(find.byType(VerticalDivider), findsNothing);
  });

  testWidgets('a new size loses nothing', variant: linux, (tester) async {
    await start(tester, FakeSystem());
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), 'not sent yet');

    tester.view.physicalSize = narrow;
    await tester.pumpAndSettle();
    expect(find.byType(VerticalDivider), findsNothing);
    expect(find.text('not sent yet'), findsOneWidget);
    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(find.text('Marta'), findsOneWidget);

    tester.view.physicalSize = wide;
    await tester.pumpAndSettle();
    expect(find.text('Choose a chat'), findsOneWidget);
    expect(isSelected(tester, 'Bob'), isFalse, reason: 'it was closed');
  });

  testWidgets('deleting the open chat leaves the list', variant: linux, (
    tester,
  ) async {
    await start(tester, FakeSystem());
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Details'));
    await tester.pumpAndSettle();
    await tester.dragUntilVisible(
      find.text('Delete chat'),
      find.byType(PageList),
      const Offset(0, -100),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete chat'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Delete'));
    await tester.pumpAndSettle();
    expect(find.text('Bob'), findsNothing);
    expect(find.text('Marta'), findsOneWidget);
    expect(find.text('Choose a chat'), findsOneWidget);
  });

  testWidgets('enter sends and shift starts a line', variant: linux, (
    tester,
  ) async {
    final tacita = await start(tester, FakeSystem());
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    final field = tester.widget<TextField>(find.byType(TextField));
    expect(tester.testTextInput.hasAnyClients, isTrue, reason: 'ready to type');

    field.controller!.text = 'hello';
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    await tester.pumpAndSettle();
    expect(tacita.messageLists['Bob'], isEmpty);

    // Enter confirms the character that is being composed.
    field.controller!.value = const TextEditingValue(
      text: 'hello',
      composing: TextRange(start: 0, end: 5),
    );
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(tacita.messageLists['Bob'], isEmpty);

    field.controller!.value = const TextEditingValue(text: 'hello');
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(tacita.messageLists['Bob']!.single.text, 'hello');
    expect(field.controller!.text, isEmpty);
    expect(tester.testTextInput.hasAnyClients, isTrue, reason: 'and go on');
  });

  testWidgets('news is shown while another window is in use', variant: linux, (
    tester,
  ) async {
    // Whatever the switch says: it is about closing the window.
    final system = FakeSystem();
    final tacita = await start(tester, system);
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    final refreshes = tacita.refreshes;

    await become(tester, AppLifecycleState.inactive);
    receive(tacita, 'Bob', 'one');
    await tester.pumpAndSettle();
    expect(system.shown, {'Bob': 1});
    expect(system.text, ('Bob', 'New message'));
    receive(tacita, 'Bob', 'two');
    await tester.pumpAndSettle();
    expect(system.text, ('Bob', '2 new messages'));
    expect(tacita.unread, {'Bob': 2}, reason: 'nobody has read it');
    expect(tacita.idle, isFalse, reason: 'the window is still visible');

    await become(tester, AppLifecycleState.resumed);
    expect(system.shown, isEmpty);
    expect(tacita.unread, isEmpty);
    expect(tacita.refreshes, refreshes, reason: 'it was never away');
  }, skip: inBrowser);

  testWidgets('an open chat is read on coming back', variant: linux, (
    tester,
  ) async {
    final tacita = await start(tester, null);
    await tester.tap(find.text('Bob'));
    await tester.pumpAndSettle();
    await become(tester, AppLifecycleState.inactive);
    receive(tacita, 'Bob', 'one');
    await tester.pumpAndSettle();
    expect(tacita.unread, {'Bob': 1});
    await become(tester, AppLifecycleState.resumed);
    expect(tacita.unread, isEmpty);
  });

  testWidgets('a notification opens its chat', variant: linux, (tester) async {
    final system = FakeSystem();
    await start(tester, system);
    system.opened = 'Marta';
    await system.call(tester, 'opened');
    expect(isSelected(tester, 'Marta'), isTrue);
  });

  testWidgets('only what a computer has is offered', variant: linux, (
    tester,
  ) async {
    final system = FakeSystem();
    await start(tester, system, chats: []);
    await tester.tap(find.text('I have an invite or an ID'));
    await tester.pumpAndSettle();
    expect(find.text('Scan a QR code'), findsNothing);
    await tester.pageBack();
    await tester.pumpAndSettle();
    await tester.tap(find.text('Create an invite'));
    await tester.pumpAndSettle();
    expect(find.byTooltip('Choose from contacts'), findsNothing);
    await tester.tap(find.text('Create'));
    await tester.pumpAndSettle();
    expect(find.text('Copy'), findsOneWidget);
    expect(find.text('Share'), findsNothing);

    await tester.tap(find.byTooltip('Notifications'));
    await tester.pumpAndSettle();
    expect(find.textContaining('Closing the window'), findsOneWidget);
    await tester.tap(find.byType(Switch));
    await tester.pumpAndSettle();
    expect(system.on, isTrue);
  });

  testWidgets('a locked keyring is explained', variant: linux, (tester) async {
    await tester.pumpWidget(
      TacitaApp(open: () async => throw Problem.locked, system: null),
    );
    await tester.pumpAndSettle();
    expect(find.textContaining('keyring'), findsOneWidget);
  });
}
