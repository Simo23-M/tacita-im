import 'package:flutter/widgets.dart';
import 'package:flutter_rust/src/rust/api/mls.dart';
import 'package:flutter_rust/src/rust/frb_generated.dart';

const probe = 'ciao da Tacita';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await RustLib.init();
  runApp(const SpikeApp());
}

class SpikeApp extends StatefulWidget {
  const SpikeApp({super.key});

  @override
  State<SpikeApp> createState() => _SpikeAppState();
}

class _SpikeAppState extends State<SpikeApp> {
  final Future<RoundTrip> _result = mlsRoundTrip(text: probe);

  @override
  Widget build(BuildContext context) {
    return ColoredBox(
      color: const Color(0xFFFAFAF8),
      child: Directionality(
        textDirection: TextDirection.ltr,
        child: Center(
          child: FutureBuilder(
            future: _result,
            builder: (context, snapshot) {
              final text = switch (snapshot) {
                AsyncSnapshot(:final data?) =>
                  'OK: ${data.decrypted} (${data.ciphertextLen} bytes encrypted)',
                AsyncSnapshot(:final error?) => 'FAILED: $error',
                _ => 'Running…',
              };
              return Text(
                text,
                style: const TextStyle(color: Color(0xFF1A1A1A), fontSize: 18),
              );
            },
          ),
        ),
      ),
    );
  }
}
