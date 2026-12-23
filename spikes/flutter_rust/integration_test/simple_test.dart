import 'package:flutter_rust/main.dart';
import 'package:flutter_rust/src/rust/api/mls.dart';
import 'package:flutter_rust/src/rust/frb_generated.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() async => await RustLib.init());

  testWidgets('OpenMLS round trip through the bridge', (tester) async {
    final result = await mlsRoundTrip(text: probe);
    expect(result.decrypted, probe);
    expect(result.ciphertextLen, greaterThan(probe.length));
  });

  testWidgets('the UI shows the result', (tester) async {
    await tester.pumpWidget(const SpikeApp());
    await tester.pumpAndSettle(const Duration(milliseconds: 100));
    expect(find.textContaining('OK: $probe'), findsOneWidget);
  });
}
