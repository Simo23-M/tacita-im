import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../file_view.dart';
import '../layout.dart';
import '../readable_text.dart';
import '../report.dart';
import '../system.dart';
import '../theme.dart';

/// Reporting a problem. The app sends nothing: it prepares a text that the person reads
/// first, and then publishes on GitHub or copies.
class ReportScreen extends StatefulWidget {
  const ReportScreen({required this.system, this.onClose, super.key});

  final System? system;

  /// How to go back, where there is no navigator that knows.
  final VoidCallback? onClose;

  @override
  State<ReportScreen> createState() => _ReportScreenState();
}

class _ReportScreenState extends State<ReportScreen> {
  final _story = TextEditingController();
  Details? _details;
  bool _attach = true;

  @override
  void initState() {
    super.initState();
    unawaited(_read());
  }

  Future<void> _read() async {
    final details = await Details.read(widget.system);
    if (mounted) setState(() => _details = details);
  }

  @override
  void dispose() {
    _story.dispose();
    super.dispose();
  }

  Details? get _attached => _attach ? _details : null;

  Future<void> _copy({String? done}) async {
    final strings = Strings.of(context);
    await attempt(
      context,
      () => Clipboard.setData(
        ClipboardData(text: reportText(_story.text, _attached)),
      ),
      done: done ?? strings.reportCopied,
    );
  }

  Future<void> _publish() async {
    final strings = Strings.of(context);
    final link = reportLink(_story.text, _attached);
    final opened = link != null && await widget.system!.openLink(link);
    if (opened || !mounted) return;
    // It must not be lost.
    await _copy(done: strings.reportNoBrowser);
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    final details = _details;
    return Scaffold(
      appBar: AppBar(
        leading: widget.onClose == null
            ? null
            : BackButton(onPressed: widget.onClose),
        title: Text(strings.report),
      ),
      body: SafeArea(
        child: PageList(
          children: [
            Text(strings.reportBody, style: muted),
            const SizedBox(height: 24),
            TextField(
              controller: _story,
              minLines: 4,
              maxLines: 10,
              maxLength: 1500,
              textCapitalization: TextCapitalization.sentences,
              decoration: InputDecoration(
                labelText: strings.reportStory,
                alignLabelWithHint: true,
                border: const OutlineInputBorder(),
              ),
            ),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: Text(strings.reportDetails),
              subtitle: Text(strings.reportDetailsHelp),
              value: _attach,
              onChanged: (on) => setState(() => _attach = on),
            ),
            if (_attach && details != null)
              Container(
                width: double.infinity,
                margin: const EdgeInsets.only(top: 8),
                padding: const EdgeInsets.all(12),
                decoration: BoxDecoration(
                  color: Palette.of(context).received,
                  borderRadius: BorderRadius.circular(8),
                ),
                child: ReadableText(
                  details.text(),
                  style: const TextStyle(fontSize: 13),
                ),
              ),
            const SizedBox(height: 24),
            ValueListenableBuilder(
              valueListenable: _story,
              builder: (context, story, _) {
                final ready = story.text.trim().isNotEmpty && details != null;
                return Wrap(
                  spacing: 12,
                  runSpacing: 12,
                  children: [
                    if (widget.system != null)
                      FilledButton(
                        onPressed: ready ? () => unawaited(_publish()) : null,
                        child: Text(strings.reportPublish),
                      ),
                    OutlinedButton(
                      onPressed: ready ? () => unawaited(_copy()) : null,
                      child: Text(strings.copy),
                    ),
                  ],
                );
              },
            ),
            const SizedBox(height: 16),
            Text(strings.reportPublic, style: muted),
          ],
        ),
      ),
    );
  }
}
