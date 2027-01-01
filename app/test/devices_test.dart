import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/rust/api.dart';

import 'fake.dart';
import 'fake_system.dart';

const _phone = OwnDevice(id: 'a', name: 'Phone', first: true, this_: true);
const _pc = OwnDevice(id: 'b', name: 'Desk', first: false, this_: false);

/// One account on several devices. Not from a browser, which is not one of them.
void main() {
  late FakeSystem system;
  setUp(() {
    system = FakeSystem();
    TestWidgetsFlutterBinding.ensureInitialized()
        .handleAppLifecycleStateChanged(AppLifecycleState.resumed);
  });

  Future<void> tap(WidgetTester tester, Finder finder) async {
    await tester.ensureVisible(finder);
    await tester.pumpAndSettle();
    await tester.tap(finder);
    await tester.pumpAndSettle();
  }

  Future<void> start(
    WidgetTester tester,
    FakeTacita tacita, {
    Future<Tacita> Function()? open,
    Future<void> Function()? erase,
  }) async {
    tester.view.physicalSize = const Size(400, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      TacitaApp(
        open: open ?? () async => tacita,
        erase: erase,
        system: system.attach(tester),
      ),
    );
    await tester.pumpAndSettle();
  }

  Future<void> openDevices(WidgetTester tester) async {
    await tap(tester, find.byTooltip('Profile'));
    await tap(tester, find.text('Devices'));
  }

  Future<void> change(WidgetTester tester, FakeTacita tacita) async {
    tacita.update(AppUpdate.chats);
    await tester.pumpAndSettle();
  }

  group('the first device', () {
    testWidgets('lets in one that shows the same digits', (tester) async {
      final tacita = FakeTacita()..add('Bob', ChatState.ready);
      await start(tester, tacita);
      await openDevices(tester);
      await tap(tester, find.text('Link a device'));
      expect(tacita.deviceChanges, isEmpty);
      await tap(tester, find.text('Show the code'));
      expect(find.bySemanticsLabel('QR code to link a device'), findsOneWidget);

      tacita.candidates.add(
        const NewDevice(
          id: 7,
          name: 'Desk',
          digits: '1234 5678',
          approved: false,
        ),
      );
      await change(tester, tacita);
      expect(find.text('1234 5678'), findsOneWidget);
      await tap(tester, find.text('They are the same'));
      expect(find.textContaining('Linking Desk'), findsOneWidget);
      tacita.candidates.clear();
      tacita.deviceList.addAll([_phone, _pc]);
      await change(tester, tacita);
      expect(find.textContaining('Desk is linked'), findsOneWidget);
      await tap(tester, find.text('Done'));
      expect(tacita.deviceChanges, ['show', 'approve 7 from Phone', 'hide']);
      expect(find.text('This device · First device'), findsOneWidget);
      expect(find.text('Desk'), findsOneWidget);
    });

    testWidgets('refuses one with other digits, and goes on', (tester) async {
      final tacita = FakeTacita()..deviceList.addAll([_phone, _pc]);
      await start(tester, tacita);
      await openDevices(tester);
      await tap(tester, find.text('Link a device'));
      // They meet where the others are.
      expect(find.text('Relay'), findsNothing);
      await tap(tester, find.text('Show the code'));
      tacita.candidates.add(
        const NewDevice(id: 9, name: '', digits: '1 2', approved: false),
      );
      await change(tester, tacita);
      expect(find.textContaining('A device wants'), findsOneWidget);
      await tap(tester, find.text('They are different'));
      expect(find.bySemanticsLabel('QR code to link a device'), findsOneWidget);
      expect(tacita.deviceChanges, ['show', 'refuse 9']);
    });

    testWidgets('removes another after asking', (tester) async {
      final tacita = FakeTacita()..deviceList.addAll([_phone, _pc]);
      await start(tester, tacita);
      await openDevices(tester);
      expect(find.byTooltip('Remove Phone'), findsNothing);
      await tap(tester, find.byTooltip('Remove Desk'));
      expect(tacita.deviceChanges, isEmpty);
      await tap(tester, find.text('Remove'));
      expect(tacita.deviceChanges, ['unlink b']);
      expect(find.text('Desk'), findsNothing);
    });
  });

  testWidgets('another device can only look', (tester) async {
    final tacita = FakeTacita()
      ..deviceList.addAll(const [
        OwnDevice(id: 'a', name: 'Phone', first: true, this_: false),
        OwnDevice(id: 'b', name: 'Desk', first: false, this_: true),
      ]);
    await start(tester, tacita);
    await openDevices(tester);
    expect(find.text('Link a device'), findsNothing);
    expect(find.byIcon(Icons.close), findsNothing);
    expect(find.textContaining('use the first one'), findsOneWidget);
  });

  testWidgets('a new device enters an account', (tester) async {
    final tacita = FakeTacita();
    await start(tester, tacita);
    await tap(tester, find.text('Use an account I already have'));
    await tester.enterText(find.byType(TextField).last, goodInvite);
    await tester.pump();
    await tap(tester, find.text('Link this device'));
    expect(tacita.digits, isNull);
    await tester.enterText(find.byType(TextField).last, goodDevice);
    await tester.pump();
    await tap(tester, find.text('Link this device'));
    expect(find.text('1234 5678'), findsOneWidget);
    expect(tacita.deviceChanges, ['ask as Phone']);

    // One can change one's mind, also after closing the app.
    await tap(tester, find.byType(BackButton));
    await tap(tester, find.text('Use an account I already have'));
    await tap(tester, find.text('Cancel'));
    expect(tacita.deviceChanges.last, 'cancel');
    await tester.enterText(find.byType(TextField).last, goodDevice);
    await tester.pump();
    await tap(tester, find.text('Link this device'));

    tacita
      ..digits = null
      ..deviceList.addAll([_phone, _pc])
      ..add('Bob', ChatState.ready);
    await change(tester, tacita);
    expect(find.text('Bob'), findsOneWidget);
    expect(find.text('1234 5678'), findsNothing);
  });

  testWidgets('the code of a device is not an invite', (tester) async {
    await start(tester, FakeTacita());
    await tap(tester, find.text('I have an invite or an ID'));
    await tester.enterText(find.byType(TextField).last, goodDevice);
    await tester.pump();
    await tap(tester, find.text('Next'));
    expect(find.textContaining('links another device'), findsOneWidget);
    expect(find.text('Accept'), findsNothing);
  });

  group('a removed device', () {
    testWidgets('deletes everything and begins again', (tester) async {
      final old = FakeTacita()..add('Bob', ChatState.ready);
      final fresh = FakeTacita();
      final opened = [old, fresh];
      var erased = 0;
      await start(
        tester,
        old,
        open: () async => opened.removeAt(0),
        erase: () async {
          // Not while the database is open.
          expect(old.closed, isTrue);
          erased++;
        },
      );
      await tap(tester, find.text('Bob'));
      old.update(AppUpdate.unlinked);
      await tester.pumpAndSettle();
      expect(erased, 1);
      expect(find.textContaining('was removed'), findsOneWidget);
      await tap(tester, find.text('Done'));
      expect(find.text('Bob'), findsNothing);
      expect(find.text('Use an account I already have'), findsOneWidget);
    });

    testWidgets('does it also if it was closed meanwhile', (tester) async {
      final old = FakeTacita()
        ..unlinked = true
        ..add('Bob', ChatState.closed);
      final opened = [old, FakeTacita()];
      var erased = 0;
      await start(
        tester,
        old,
        open: () async => opened.removeAt(0),
        erase: () async => erased++,
      );
      expect((erased, old.closed), (1, true));
      expect(find.text('Bob'), findsNothing);
      expect(find.textContaining('was removed'), findsOneWidget);
    });
  });

  testWidgets('the details say from how many devices they read', (
    tester,
  ) async {
    final tacita = FakeTacita()
      ..theirDevices = 2
      ..add('Bob', ChatState.ready);
    await start(tester, tacita);
    await tester.longPress(find.text('Bob'));
    await tester.pumpAndSettle();
    await tap(tester, find.text('Details'));
    expect(find.textContaining('from 2 devices'), findsOneWidget);
  });

  testWidgets('a call answered elsewhere goes away in silence', (tester) async {
    final tacita = FakeTacita()..add('Bob', ChatState.ready);
    await start(tester, tacita);
    tacita.setCall('Bob', CallPhase.ringing, outgoing: false);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('Incoming call'), findsAny);
    tacita.setCall('Bob', CallPhase.elsewhere, outgoing: false);
    await tester.pumpAndSettle();
    expect(find.text('Call ended'), findsNothing);
    expect(find.text('Bob'), findsOneWidget);
  });
}
