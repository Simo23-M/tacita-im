import 'package:material_ui/material_ui.dart';

import 'src/app.dart';
import 'src/journal.dart';
import 'src/open.dart';
import 'src/rust/api.dart';
import 'src/rust/frb_generated.dart';
import 'src/system.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  journal.listen();
  await RustLib.init();
  journal.core = coreTroubles;
  runApp(
    TacitaApp(open: openTacita, erase: eraseTacita, system: System.find()),
  );
}
