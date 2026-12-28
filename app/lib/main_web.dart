import 'package:material_ui/material_ui.dart';

import 'src/browser/page_app.dart';
import 'src/browser/page_link.dart';
import 'src/browser/page_system.dart';
import 'src/browser/page_web.dart';
import 'src/journal.dart';
import 'src/system.dart';

/// The page that shows the chats of a device: see ADR 0033. Built by `tool/build_page.sh`.
void main() {
  WidgetsFlutterBinding.ensureInitialized();
  journal.listen();
  servePage();
  runApp(PageApp(start: _start, system: System.find()));
}

PageLink _start() {
  final link = PageLink(open: openChannel, connect: WebLine.new);
  // So that the device knows at once that nobody reads any more.
  onLeaving(() => link.tacita.bye());
  return link;
}
