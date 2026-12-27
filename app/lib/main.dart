import 'package:material_ui/material_ui.dart';

import 'src/app.dart';
import 'src/open.dart';
import 'src/rust/frb_generated.dart';
import 'src/system.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await RustLib.init();
  runApp(TacitaApp(open: openTacita, system: System.find()));
}
