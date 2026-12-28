import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../layout.dart';
import '../model.dart';
import '../readable_text.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'new_chat.dart';

/// Makes this the device of a company, by proving that it controls a web domain.
class CompanyScreen extends StatefulWidget {
  const CompanyScreen({super.key});

  @override
  State<CompanyScreen> createState() => _CompanyScreenState();
}

class _CompanyScreenState extends State<CompanyScreen> with Submitting {
  final _domain = TextEditingController();
  bool _loading = false;
  bool _loaded = false;

  /// The domain that this device speaks for already.
  String? _current;

  /// What to publish, once the domain has been written.
  DnsRecord? _record;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_loading) return;
    _loading = true;
    unawaited(submit(_load));
  }

  @override
  void dispose() {
    _domain.dispose();
    super.dispose();
  }

  Future<void> _load(AppModel model) async {
    _current = await model.tacita.company();
    _loaded = true;
  }

  Future<void> _next() => submit((model) async {
    _record = await model.tacita.companyRecord(domain: _domain.text);
  });

  Future<void> _check() => submit((model) async {
    await model.tacita.becomeCompany(domain: _domain.text);
    await _load(model);
    await model.reload();
  });

  Future<void> _leave() => submit((model) async {
    await model.tacita.leaveCompany();
    _record = null;
    await _load(model);
    await model.reload();
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    final heading = Theme.of(context).textTheme.titleMedium;
    return Scaffold(
      appBar: AppBar(title: Text(strings.companyMode)),
      body: SafeArea(
        child: PageList(
          children: [
            if (_current case final current?) ...[
              Text(strings.companyNow(current), style: heading),
              const SizedBox(height: 8),
              Text(strings.companyNowBody, style: muted),
              const SizedBox(height: 32),
              OutlinedButton(
                onPressed: busy ? null : _leave,
                child: Text(strings.leaveCompany),
              ),
              const SizedBox(height: 12),
              Text(strings.leaveCompanyBody, style: muted),
            ] else if (_loaded) ...[
              Text(strings.companyModeBody, style: muted),
              const SizedBox(height: 24),
              Label(strings.domainLabel),
              TextField(
                controller: _domain,
                enabled: !busy,
                autocorrect: false,
                enableSuggestions: false,
                keyboardType: TextInputType.url,
                decoration: InputDecoration(helperText: strings.domainHelp),
                // The record was for another domain.
                onChanged: (_) => setState(() => _record = null),
              ),
              if (_record case final record?) ...[
                const SizedBox(height: 32),
                Text(strings.recordTitle, style: heading),
                const SizedBox(height: 8),
                Text(strings.recordBody, style: muted),
                const SizedBox(height: 16),
                _Copyable(strings.recordName, record.name),
                const SizedBox(height: 12),
                _Copyable(strings.recordValue, record.value),
              ],
              const SizedBox(height: 32),
              FilledButton(
                onPressed: busy ? null : (_record == null ? _next : _check),
                child: Text(
                  _record == null
                      ? strings.next
                      : busy
                      ? strings.checking
                      : strings.check,
                ),
              ),
            ],
            problemText,
          ],
        ),
      ),
    );
  }
}

class _Copyable extends StatefulWidget {
  const _Copyable(this.label, this.text);

  final String label;
  final String text;

  @override
  State<_Copyable> createState() => _CopyableState();
}

class _CopyableState extends State<_Copyable> {
  bool _copied = false;

  Future<void> _copy() async {
    await Clipboard.setData(ClipboardData(text: widget.text));
    if (mounted) setState(() => _copied = true);
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return Container(
      padding: const EdgeInsetsDirectional.fromSTEB(16, 8, 4, 12),
      decoration: BoxDecoration(
        color: Palette.of(context).received,
        borderRadius: BorderRadius.circular(12),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  _copied ? strings.recordCopied : widget.label,
                  style: TextStyle(color: Palette.of(context).muted),
                ),
              ),
              IconButton(
                tooltip: strings.copyRecord(widget.label),
                icon: Icon(_copied ? Icons.check : Icons.copy, size: 20),
                onPressed: () => unawaited(_copy()),
              ),
            ],
          ),
          Padding(
            padding: const EdgeInsetsDirectional.only(end: 12),
            child: ReadableText(
              widget.text,
              style: const TextStyle(fontFamily: 'monospace', fontSize: 14),
            ),
          ),
        ],
      ),
    );
  }
}
