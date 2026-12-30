import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_system.dart';

void main() {
  Future<FakeTacita> start(
    WidgetTester tester,
    void Function(FakeTacita) prepare, {
    Size size = const Size(360, 780),
  }) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    final tacita = FakeTacita();
    prepare(tacita);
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

  Future<FakeTacita> details(WidgetTester tester, GroupInfo group) async {
    final tacita = await start(tester, (it) => it.addGroup('Trip', group));
    await tap(tester, find.text('Trip'));
    await tap(tester, find.byTooltip('Details'));
    return tacita;
  }

  testWidgets('a group is created with some of the contacts', (tester) async {
    final tacita = await start(tester, (it) {
      it.add('Alice', ChatState.ready);
      it.add('Bob', ChatState.ready);
      it.add('Carol', ChatState.invited);
      it.add('Dan', ChatState.closed);
      it.yourNames['Alice'] = 'Sam';
      it.addGroup('Other', groupOf());
    });
    await tap(tester, find.byTooltip('New chat'));
    await tap(tester, find.text('New group'));
    expect(find.byType(CheckboxListTile), findsNWidgets(2));
    final create = find.widgetWithText(FilledButton, 'Create group');
    await tap(tester, find.text('Bob'));
    await tester.ensureVisible(create);
    expect(tester.widget<FilledButton>(create).enabled, isFalse);
    await tester.enterText(find.byType(TextField).first, ' ');
    await tester.pump();
    expect(tester.widget<FilledButton>(create).enabled, isFalse);
    await tester.enterText(find.byType(TextField).first, 'Trip');
    await tap(tester, find.text('Bob'));
    expect(tester.widget<FilledButton>(create).enabled, isFalse);
    await tap(tester, find.text('Bob'));

    // Nothing is lost if it fails.
    tacita.failure = Problem.oldRelay;
    await tap(tester, create);
    expect(find.textContaining('too old'), findsOneWidget);
    tacita.failure = null;
    await tap(tester, create);
    expect(tacita.changes, ['create Trip as Sam with Bob']);
    expect(find.widgetWithText(AppBar, 'Trip'), findsOneWidget);
  });

  testWidgets('without contacts there is no group to create', (tester) async {
    await start(tester, (it) => it.add('Carol', ChatState.invited));
    await tap(tester, find.byTooltip('New chat'));
    expect(find.text('Create an invite'), findsOneWidget);
    expect(find.text('New group'), findsNothing);
  });

  testWidgets('an invite is accepted with a name of choice', (tester) async {
    final tacita = await start(tester, (it) {
      it.add('Alice', ChatState.ready, [
        groupInvite('Mine', sent: true, open: false),
        groupInvite('Old', open: false),
        groupInvite('Trip'),
      ]);
      it.yourNames['Alice'] = 'Sam';
    });
    expect(
      find.textContaining('an invite to the group “Mine”'),
      findsOneWidget,
    );
    await tap(tester, find.text('Alice'));
    expect(find.textContaining('Invites you'), findsNWidgets(2));
    await tap(tester, find.text('Join'));
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(tacita.changes, isEmpty);

    await tap(tester, find.text('Join'));
    final dialog = find.byType(AlertDialog);
    final field = find.descendant(of: dialog, matching: find.byType(TextField));
    expect(tester.widget<TextField>(field).controller!.text, 'Sam');
    await tester.enterText(field, 'Sammy');
    tacita.failure = Problem.relayUnreachable;
    final join = find.descendant(of: dialog, matching: find.text('Join'));
    await tap(tester, join);
    expect(find.textContaining('does not answer'), findsOneWidget);
    tacita.failure = null;
    await tap(tester, join);
    expect(tacita.changes, ['join Trip as Sammy']);
    expect(find.text('Waiting to be let in'), findsOneWidget);
    expect(find.byType(TextField), findsNothing);

    // Someone opened the door while this was on the screen.
    tacita.chatList.removeLast();
    tacita.addGroup('Trip', groupOf());
    tacita.update(AppUpdate.chats);
    await tester.pumpAndSettle();
    expect(find.byType(TextField), findsOneWidget);
  });

  testWidgets('messages say who wrote them, once in a row', (tester) async {
    await start(tester, (it) {
      it.addGroup(
        'Trip',
        groupOf(),
        messages: [
          'five'.from(outgoing: false, author: 'Bob'),
          'four'.from(outgoing: true),
          'three'.from(outgoing: false, author: 'Alice'),
          'two'.from(outgoing: false, author: 'Alice'),
          'one'.from(outgoing: false, author: 'Bob'),
        ],
      );
    });
    expect(find.text('Bob: five'), findsOneWidget);
    await tap(tester, find.text('Trip'));
    expect(find.text('Alice'), findsOneWidget);
    expect(find.text('Bob'), findsNWidgets(2));
    expect(
      tester.getTopLeft(find.text('Alice')).dy,
      lessThan(tester.getTopLeft(find.text('two')).dy),
    );
  });

  testWidgets('what happens in a group is told in words', (tester) async {
    const kinds = GroupEventKind.values;
    await start(tester, (it) {
      it.addGroup(
        'Trip',
        groupOf(),
        messages: [
          event(GroupEventKind.created),
          for (final kind in [
            GroupEventKind.added,
            GroupEventKind.removed,
            GroupEventKind.appointed,
            GroupEventKind.dismissed,
          ]) ...[
            event(kind, person: 'Bob'),
            event(kind, author: 'Alice', person: 'Bob'),
            event(kind, author: 'Alice', aboutYou: true),
          ],
          event(GroupEventKind.left, author: 'Bob'),
          event(GroupEventKind.renamed, name: 'Sea'),
          event(GroupEventKind.renamed, author: 'Alice', name: 'Sea'),
          event(GroupEventKind.opened),
          event(GroupEventKind.restricted, author: 'Alice'),
          event(GroupEventKind.deviceAdded, aboutYou: true),
          event(GroupEventKind.deviceAdded, author: 'Bob', person: 'Bob'),
          event(GroupEventKind.deviceRemoved, author: 'Bob', person: 'Bob'),
          event(GroupEventKind.timed, author: 'Alice', lasting: 3600),
          event(GroupEventKind.timed),
        ],
      );
    }, size: const Size(360, 1600));
    expect(kinds, hasLength(12), reason: 'the list above has them all');
    await tap(tester, find.text('Trip'));
    for (final text in [
      'You created the group',
      'You added Bob',
      'Alice added Bob',
      'Alice added you',
      'You removed Bob',
      'Alice removed Bob',
      'Alice removed you',
      'You made Bob an administrator',
      'Alice made Bob an administrator',
      'Alice made you an administrator',
      'You are no longer an administrator',
      'Bob left the group',
      'Alice made the next messages disappear after 1 hour',
      'You made the next messages stay',
      'You renamed the group “Sea”',
      'Alice renamed the group “Sea”',
      'Now everyone can add people',
      'Now only administrators can add people',
      'You read from one more device',
      'Bob reads from one more device',
      'Bob reads from one device less',
    ]) {
      expect(find.text(text), findsOneWidget, reason: text);
    }
    expect(find.text('Bob is no longer an administrator'), findsNWidgets(2));
  });

  testWidgets('an administrator manages the group', (tester) async {
    final tacita = await details(
      tester,
      groupOf(
        admin: true,
        members: [
          member('Me', you: true, admin: true),
          member('Alice', admin: true, theirName: 'Ali'),
          member('Bob', known: false),
        ],
        contacts: [const GroupGuest(chat: 'c1', name: 'Carol')],
        invited: [const GroupGuest(chat: 'c2', name: 'Dan')],
      ),
    );
    expect(find.text('Members (3)'), findsOneWidget);
    expect(find.text('You'), findsOneWidget);
    expect(find.textContaining('Calls themselves “Ali”'), findsOneWidget);
    expect(find.text('You have no chat with this person'), findsOneWidget);
    expect(find.byTooltip('Change Me'), findsNothing);

    await tap(tester, find.byTooltip('Change Alice'));
    await tap(tester, find.text('No longer administrator'));
    await tap(tester, find.byTooltip('Change Bob'));
    await tap(tester, find.text('Make administrator'));
    await tap(tester, find.byTooltip('Change Bob'));
    await tap(tester, find.text('Remove from group'));
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    await tap(tester, find.byTooltip('Change Bob'));
    await tap(tester, find.text('Remove from group'));
    await tap(tester, find.widgetWithText(TextButton, 'Remove from group'));
    await tap(tester, find.text('Carol'));
    await tap(tester, find.byTooltip('Cancel the invite to Dan'));
    await tap(tester, find.byType(SwitchListTile));
    final name = find.widgetWithText(TextField, 'Trip');
    await tester.ensureVisible(name);
    await tester.enterText(name, 'Sea');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pumpAndSettle();
    expect(tacita.changes, [
      'admin Alice false',
      'admin Bob true',
      'remove Bob',
      'invite c1',
      'cancel c2',
      'open true',
      'rename Sea',
    ]);
  });

  testWidgets('the others see only what they may do', (tester) async {
    final people = [member('Me', you: true), member('Alice', admin: true)];
    const contacts = [GroupGuest(chat: 'c1', name: 'Carol')];
    final tacita = await details(
      tester,
      groupOf(members: people, contacts: contacts),
    );
    expect(find.text('Administrator'), findsOneWidget);
    expect(find.byTooltip('Change Alice'), findsNothing);
    expect(find.text('Add people'), findsNothing);
    expect(find.byType(SwitchListTile), findsNothing);
    expect(find.text('Group name'), findsNothing);

    // An administrator lets everyone add people.
    tacita.groups['Trip'] = groupOf(
      members: people,
      contacts: contacts,
      open: true,
    );
    tacita.update(AppUpdate.chats);
    await tester.pumpAndSettle();
    await tap(tester, find.text('Carol'));
    expect(tacita.changes, ['invite c1']);
    expect(find.byType(SwitchListTile), findsNothing);
  });

  testWidgets('a change that is on its way is shown', (tester) async {
    await details(tester, groupOf(admin: true, changing: true));
    expect(find.text('Saving the change…'), findsOneWidget);
    await tester.dragUntilVisible(
      find.byType(SwitchListTile),
      find.byType(ListView).last,
      const Offset(0, -100),
    );
    final tile = tester.widget<SwitchListTile>(find.byType(SwitchListTile));
    expect(tile.onChanged, isNull);
  });

  testWidgets('the only administrator is told to choose another', (
    tester,
  ) async {
    final tacita = await details(tester, groupOf(admin: true));
    tacita.failure = Problem.lastAdmin;
    await tap(tester, find.text('Leave group'));
    await tap(tester, find.text('Leave'));
    // Where the person is looking, not at the top of the page.
    expect(find.textContaining('Choose another first'), findsOneWidget);
    expect(tacita.chatList, hasLength(1));
    tacita.failure = null;
    await tap(tester, find.widgetWithText(OutlinedButton, 'Leave group'));
    await tap(tester, find.text('Leave'));
    expect(tacita.chatList, isEmpty);
    expect(find.text('No chats yet'), findsOneWidget);
  });

  testWidgets('after being removed the group can be read and deleted', (
    tester,
  ) async {
    final tacita = await start(tester, (it) {
      it.addGroup(
        'Trip',
        groupOf(),
        state: ChatState.closed,
        messages: ['hello'.from(outgoing: false, author: 'Alice')],
      );
    });
    expect(find.text('You are no longer in this group'), findsOneWidget);
    await tap(tester, find.text('Trip'));
    expect(find.text('hello'), findsOneWidget);
    expect(find.textContaining('first delete it'), findsOneWidget);
    expect(find.byType(TextField), findsNothing);
    await tap(tester, find.byTooltip('Details'));
    expect(find.textContaining('Members'), findsNothing);
    await tap(tester, find.text('Delete group'));
    await tap(tester, find.text('Delete'));
    expect(tacita.chatList, isEmpty);
  });

  testWidgets('a group that cannot be read can still be left', (tester) async {
    final tacita = await start(tester, (it) => it.addGroup('Trip', groupOf()));
    await tap(tester, find.text('Trip'));
    tacita.failure = Problem.storage;
    await tap(tester, find.byTooltip('Details'));
    expect(find.textContaining('could not save or read'), findsOneWidget);
    expect(find.text('Leave group'), findsOneWidget);
  });
}
