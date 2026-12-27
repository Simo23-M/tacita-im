import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../layout.dart';
import '../model.dart';
import '../problem.dart';
import '../qr_view.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'scan.dart';

/// Two devices compare the safety codes by showing them to each other.
class CompareScreen extends StatefulWidget {
  const CompareScreen({required this.id, super.key});

  final String id;

  @override
  State<CompareScreen> createState() => _CompareScreenState();
}

class _CompareScreenState extends State<CompareScreen> {
  Future<QrCode?>? _code;

  /// Whether the codes were the same, once compared.
  bool? _same;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _code ??= ModelScope.of(context).tacita.comparisonQr(chat: widget.id);
  }

  Future<void> _scan() async {
    final model = ModelScope.of(context);
    final strings = Strings.of(context);
    final same = await Navigator.of(context).push(
      MaterialPageRoute<bool>(
        builder: (_) => ScanScreen(
          hint: strings.compareScanHint,
          wrong: strings.compareNotCode,
          read: (tacita, text) =>
              tacita.compare(chat: widget.id, scanned: text),
        ),
      ),
    );
    if (same == null || !mounted) return;
    setState(() => _same = same);
    await model.reload();
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return Scaffold(
      appBar: AppBar(title: Text(strings.compareTitle)),
      body: SafeArea(
        child: PageList(
          children: [
            if (_same case final same?)
              Padding(
                padding: const EdgeInsets.only(bottom: 24),
                child: Semantics(
                  liveRegion: true,
                  child: Text(
                    same ? strings.compareSame : strings.compareDifferent,
                    style: TextStyle(
                      fontWeight: FontWeight.w600,
                      color: same ? null : Theme.of(context).colorScheme.error,
                    ),
                  ),
                ),
              ),
            Text(
              strings.compareBody,
              style: TextStyle(color: Palette.of(context).muted),
            ),
            const SizedBox(height: 24),
            FutureBuilder(
              future: _code,
              builder: (context, snapshot) {
                if (snapshot.hasError) {
                  return Text(explain(snapshot.error!, strings));
                }
                final code = snapshot.data;
                if (code == null) return const SizedBox.shrink();
                return Center(
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 400),
                    child: ClipRRect(
                      borderRadius: BorderRadius.circular(12),
                      child: QrView(code, label: strings.compareQrLabel),
                    ),
                  ),
                );
              },
            ),
            if (defaultTargetPlatform == TargetPlatform.android) ...[
              const SizedBox(height: 24),
              FilledButton(
                onPressed: () => unawaited(_scan()),
                child: Text(strings.compareScan),
              ),
            ],
          ],
        ),
      ),
    );
  }
}
