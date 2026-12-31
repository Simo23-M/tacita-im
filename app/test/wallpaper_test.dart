import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:tacita/src/app.dart';
import 'package:tacita/src/media_image.dart';
import 'package:tacita/src/rust/api.dart';
import 'package:tacita/src/wallpaper.dart';

import 'fake.dart';
import 'fake_system.dart';

/// What is behind the messages of each chat.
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

  Future<void> tap(WidgetTester tester, Finder finder) async {
    await tester.ensureVisible(finder);
    await tester.pump();
    await tester.tap(finder);
    await settle(tester);
  }

  Future<FakeTacita> start(WidgetTester tester) async {
    tester.view.physicalSize = const Size(400, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tacita = FakeTacita()
      ..add('Bob', ChatState.ready, ['ciao'.from(outgoing: false, number: 1)])
      ..add('Carl', ChatState.ready, ['hey'.from(outgoing: false, number: 2)]);
    await tester.pumpWidget(
      TacitaApp(open: () async => tacita.opened, system: system.attach(tester)),
    );
    await settle(tester);
    return tacita;
  }

  Future<void> choose(WidgetTester tester, String chat) async {
    await tap(tester, find.text(chat));
    await tap(tester, find.byTooltip('Details'));
    await tap(tester, find.text('Wallpaper'));
  }

  Future<void> back(WidgetTester tester) async {
    await tester.pageBack();
    await settle(tester);
  }

  final photo = find.byWidgetPredicate(
    (it) => it is Image && it.image is MediaImage && it.fit == BoxFit.cover,
  );

  testWidgets('a design is behind one chat only', (tester) async {
    final tacita = await start(tester);
    await choose(tester, 'Bob');
    await tap(tester, find.text('Sea'));
    expect(tacita.wallpapers.keys, ['Bob']);
    expect(tacita.wallpapers['Bob']!.design, 'sea');
    await back(tester);
    expect(find.text('Sea'), findsOne, reason: 'the details say which one');
    await back(tester);
    expect(
      tester.widget<DesignView>(find.byType(DesignView)).design,
      Design.sea,
    );
    expect(find.text('ciao'), findsOne);
    await back(tester);
    await tap(tester, find.text('Carl'));
    expect(find.byType(DesignView), findsNothing);
  });

  testWidgets('a photo takes its place, and can be removed', (tester) async {
    final tacita = await start(tester);
    await choose(tester, 'Bob');
    await tap(tester, find.text('Night'));
    await tap(tester, find.text('Choose a photo'));
    expect(tacita.wallpapers['Bob']!.design, 'night', reason: 'none chosen');
    system.picture = Uint8List(3);
    await tap(tester, find.text('Choose a photo'));
    expect(tacita.wallpapers['Bob']!.photo, isNotNull);
    expect(photo, findsOne);
    expect(find.text('Change the photo'), findsOne);
    await back(tester);
    expect(find.text('Your photo'), findsOne);
    await back(tester);
    expect(photo, findsOne);
    await tap(tester, find.byTooltip('Details'));
    await tap(tester, find.text('Wallpaper'));
    await tap(tester, find.text('None'));
    expect(tacita.wallpapers, isEmpty);
    expect(photo, findsNothing);
  });

  testWidgets('a photo that cannot be read changes nothing', (tester) async {
    final tacita = await start(tester);
    await choose(tester, 'Bob');
    system.failure = 'too-large';
    await tap(tester, find.text('Choose a photo'));
    expect(tacita.wallpapers, isEmpty);
    expect(find.byType(SnackBar), findsOne);
  });

  testWidgets('one that only a newer app has is not shown', (tester) async {
    final tacita = await start(tester);
    tacita.wallpapers['Bob'] = const Wallpaper(design: 'moon');
    tacita.update(AppUpdate.chats);
    await settle(tester);
    await tap(tester, find.text('Bob'));
    expect(find.byType(DesignView), findsNothing);
    expect(find.text('ciao'), findsOne);
  });
}
