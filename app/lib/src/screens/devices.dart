import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../confirm.dart';
import '../layout.dart';
import '../model.dart';
import '../qr_view.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';
import 'new_chat.dart';
import 'relays.dart';
import 'scan.dart';

/// The devices with the account of this one's owner. See ADR 0039.
class DevicesScreen extends StatefulWidget {
  const DevicesScreen({super.key});

  @override
  State<DevicesScreen> createState() => _DevicesScreenState();
}

class _DevicesScreenState extends State<DevicesScreen> with Submitting {
  List<OwnDevice>? _devices;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // Again at every change: another device may have come or gone.
    unawaited(_load(ModelScope.of(context)));
  }

  Future<void> _load(AppModel model) async {
    try {
      final devices = await model.tacita.devices();
      if (mounted) setState(() => _devices = devices);
    } on Problem {
      // The banner of the chats says that they cannot be read.
    }
  }

  Future<void> _remove(OwnDevice device, String name) async {
    final strings = Strings.of(context);
    final sure = await confirm(
      context,
      title: strings.deviceRemoveTitle(name),
      body: strings.deviceRemoveBody,
      action: strings.remove,
    );
    if (!sure || !mounted) return;
    await submit((model) async {
      await model.tacita.unlinkDevice(id: device.id);
      await _load(model);
    });
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    final devices = _devices;
    final first =
        devices != null &&
        (devices.isEmpty || devices.any((it) => it.this_ && it.first));
    return Scaffold(
      appBar: AppBar(title: Text(strings.devices)),
      body: SafeArea(
        child: devices == null
            ? const SizedBox.shrink()
            : PageList(
                children: [
                  Text(strings.devicesBody, style: muted),
                  const SizedBox(height: 16),
                  for (final device in devices)
                    _row(device, strings, muted, canRemove: first),
                  const SizedBox(height: 16),
                  if (first)
                    FilledButton(
                      onPressed: busy
                          ? null
                          : () => unawaited(
                              Navigator.of(context).push(
                                MaterialPageRoute<void>(
                                  builder: (_) =>
                                      LinkDeviceScreen(known: devices),
                                ),
                              ),
                            ),
                      child: Text(strings.deviceLink),
                    )
                  else
                    Text(strings.devicesNotFirst, style: muted),
                  problemText,
                ],
              ),
      ),
    );
  }

  Widget _row(
    OwnDevice device,
    Strings strings,
    TextStyle muted, {
    required bool canRemove,
  }) {
    final name = device.name.isEmpty ? strings.deviceUnnamed : device.name;
    final notes = [
      if (device.this_) strings.deviceThis,
      if (device.first) strings.deviceFirst,
    ];
    return ListTile(
      contentPadding: EdgeInsets.zero,
      title: Text(name),
      subtitle: notes.isEmpty ? null : Text(notes.join(' · '), style: muted),
      trailing: canRemove && !device.first
          ? IconButton(
              tooltip: strings.deviceRemove(name),
              icon: const Icon(Icons.close),
              onPressed: busy ? null : () => unawaited(_remove(device, name)),
            )
          : null,
    );
  }
}

/// On the first device: shows the code, and lets in whoever shows the right digits.
class LinkDeviceScreen extends StatefulWidget {
  const LinkDeviceScreen({required this.known, super.key});

  /// Those that are already there.
  final List<OwnDevice> known;

  @override
  State<LinkDeviceScreen> createState() => _LinkDeviceScreenState();
}

class _LinkDeviceScreenState extends State<LinkDeviceScreen> with Submitting {
  final _relay = TextEditingController();
  AppModel? _model;
  DeviceCode? _code;
  List<NewDevice> _waiting = const [];

  /// The one that has just come in.
  OwnDevice? _linked;
  bool _copied = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final model = _model = ModelScope.of(context);
    if (_code != null) unawaited(_look(model));
  }

  @override
  void dispose() {
    _relay.dispose();
    // Out of sight the code must not work. Who has had a yes can still enter.
    if (_code != null) unawaited(_hide(_model!.tacita));
    super.dispose();
  }

  static Future<void> _hide(Tacita tacita) async {
    try {
      await tacita.hideDeviceCode();
    } on Problem {
      // It is written in the database that fails, and nobody has seen it.
    }
  }

  Future<void> _show() => submit((model) async {
    final code = await model.tacita.deviceCode(relay: _relay.text);
    if (!mounted) return _hide(model.tacita);
    _code = code;
  });

  /// Someone may have read the code, or come in.
  Future<void> _look(AppModel model) async {
    try {
      final waiting = await model.tacita.newDevices();
      final devices = await model.tacita.devices();
      if (!mounted) return;
      final known = {for (final device in widget.known) device.id};
      setState(() {
        _waiting = waiting;
        _linked = devices
            .where((it) => !it.this_ && !known.contains(it.id))
            .lastOrNull;
      });
    } on Problem {
      // The banner of the chats says that they cannot be read.
    }
  }

  Future<void> _answer(NewDevice device, {required bool same}) =>
      submit((model) async {
        final name = deviceName(Strings.of(context));
        same
            ? await model.tacita.approveDevice(id: device.id, thisName: name)
            : await model.tacita.refuseDevice(id: device.id);
        await _look(model);
      });

  Future<void> _copy(String text) async {
    await Clipboard.setData(ClipboardData(text: text));
    if (mounted) setState(() => _copied = true);
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return Scaffold(
      appBar: AppBar(title: Text(strings.deviceLink)),
      body: SafeArea(
        child: PageList(
          children: [
            ...switch ((_linked, _waiting, _code)) {
              (final linked?, _, _) => [
                Semantics(
                  liveRegion: true,
                  child: Text(strings.deviceLinked(_nameOf(linked.name))),
                ),
                const SizedBox(height: 24),
                FilledButton(
                  onPressed: () => Navigator.of(context).pop(),
                  child: Text(strings.done),
                ),
              ],
              (_, [final device, ...], _) => _ask(device, strings),
              (_, _, final code?) => _showCode(code, strings),
              _ => [
                Text(
                  strings.deviceLinkBody,
                  style: TextStyle(color: Palette.of(context).muted),
                ),
                // The devices meet where they already are.
                if (widget.known.isEmpty) ...[
                  const SizedBox(height: 24),
                  RelayField(_relay),
                ],
                const SizedBox(height: 32),
                FilledButton(
                  onPressed: busy ? null : () => unawaited(_start()),
                  child: Text(
                    busy ? strings.connecting : strings.deviceShowCode,
                  ),
                ),
              ],
            },
            problemText,
          ],
        ),
      ),
    );
  }

  Future<void> _start() async {
    if (_relay.text.isEmpty && widget.known.isNotEmpty) {
      // Not used, but it must be one.
      final relays = await ModelScope.read(context).tacita.relays();
      _relay.text = relays.firstOrNull?.address ?? '';
    }
    if (mounted) await _show();
  }

  String _nameOf(String name) =>
      name.isEmpty ? Strings.of(context).deviceUnnamed : name;

  List<Widget> _showCode(DeviceCode code, Strings strings) => [
    Text(
      strings.deviceLinkBody,
      style: TextStyle(color: Palette.of(context).muted),
    ),
    const SizedBox(height: 24),
    if (code.qr case final qr?) ...[
      Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 320),
          child: ClipRRect(
            borderRadius: BorderRadius.circular(12),
            child: QrView(qr, label: strings.deviceQr),
          ),
        ),
      ),
      const SizedBox(height: 24),
    ],
    OutlinedButton(
      onPressed: () => unawaited(_copy(code.text)),
      child: Text(_copied ? strings.recordCopied : strings.copy),
    ),
    const SizedBox(height: 16),
    Text(
      strings.deviceWaiting,
      style: TextStyle(color: Palette.of(context).muted),
    ),
  ];

  List<Widget> _ask(NewDevice device, Strings strings) {
    final name = _nameOf(device.name);
    if (device.approved) {
      return [
        Semantics(liveRegion: true, child: Text(strings.deviceEntering(name))),
      ];
    }
    return [
      Semantics(liveRegion: true, child: Text(strings.deviceCheck(name))),
      const SizedBox(height: 24),
      Digits(device.digits),
      const SizedBox(height: 32),
      FilledButton(
        onPressed: busy ? null : () => unawaited(_answer(device, same: true)),
        child: Text(strings.deviceSame),
      ),
      const SizedBox(height: 12),
      OutlinedButton(
        onPressed: busy ? null : () => unawaited(_answer(device, same: false)),
        child: Text(strings.deviceDifferent),
      ),
    ];
  }
}

/// On a new device: enters the account of another one.
class UseAccountScreen extends StatefulWidget {
  const UseAccountScreen({super.key});

  @override
  State<UseAccountScreen> createState() => _UseAccountScreenState();
}

class _UseAccountScreenState extends State<UseAccountScreen> with Submitting {
  final _name = TextEditingController();
  final _code = TextEditingController();

  /// What to compare, while waiting for a yes.
  String? _digits;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    unawaited(_look(ModelScope.of(context)));
    if (_name.text.isEmpty) _name.text = deviceName(Strings.of(context));
  }

  @override
  void dispose() {
    _name.dispose();
    _code.dispose();
    super.dispose();
  }

  /// Perhaps it is still waiting since the last time, or it has come in.
  Future<void> _look(AppModel model) async {
    try {
      final digits = await model.tacita.linkDigits();
      final inside = (await model.tacita.devices()).length > 1;
      if (!mounted) return;
      if (inside) return Navigator.of(context).popUntil((it) => it.isFirst);
      setState(() => _digits = digits);
    } on Problem {
      // The banner of the chats says that they cannot be read.
    }
  }

  Future<void> _scan() async {
    final strings = Strings.of(context);
    final code = await Navigator.of(context).push(
      MaterialPageRoute<String>(
        builder: (_) => ScanScreen(
          hint: strings.useAccountBody,
          wrong: strings.deviceNotCode,
          read: _codeIn,
        ),
      ),
    );
    if (code == null || !mounted) return;
    _code.text = code;
    await _link();
  }

  static Future<String?> _codeIn(Tacita tacita, String text) async {
    try {
      final code = await tacita.readCode(text: text);
      return code.kind == CodeKind.device ? text : null;
    } on Problem {
      return null;
    }
  }

  Future<void> _link() => submit((model) async {
    _digits = await model.tacita.linkTo(code: _code.text, name: _name.text);
  });

  Future<void> _cancel() => submit((model) async {
    await model.tacita.cancelLink();
    _digits = null;
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    return Scaffold(
      appBar: AppBar(title: Text(strings.useAccount)),
      body: SafeArea(
        child: PageList(
          children: [
            if (_digits case final digits?) ...[
              Semantics(liveRegion: true, child: Text(strings.deviceDigits)),
              const SizedBox(height: 24),
              Digits(digits),
              const SizedBox(height: 32),
              OutlinedButton(
                onPressed: busy ? null : _cancel,
                child: Text(strings.cancel),
              ),
            ] else ...[
              Text(strings.useAccountBody, style: muted),
              const SizedBox(height: 24),
              NameField(
                _name,
                label: strings.deviceName,
                help: strings.deviceNameHelp,
              ),
              const SizedBox(height: 24),
              Label(strings.deviceCode),
              if (canScan) ...[
                OutlinedButton(
                  onPressed: busy ? null : _scan,
                  child: Text(strings.scan),
                ),
                const SizedBox(height: 12),
              ],
              TextField(
                controller: _code,
                enabled: !busy,
                autocorrect: false,
                enableSuggestions: false,
                enableIMEPersonalizedLearning: false,
                keyboardType: TextInputType.multiline,
                minLines: 3,
                maxLines: 6,
                style: const TextStyle(fontFamily: 'monospace', fontSize: 14),
                decoration: InputDecoration(hintText: strings.deviceCodeHint),
              ),
              const SizedBox(height: 12),
              Text(strings.relayNotice, style: muted),
              const SizedBox(height: 32),
              ValueListenableBuilder(
                valueListenable: _code,
                builder: (context, code, _) => FilledButton(
                  onPressed: busy || code.text.trim().isEmpty ? null : _link,
                  child: Text(
                    busy ? strings.connecting : strings.deviceLinkThis,
                  ),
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

/// What to call this device among those of the same person, until they choose.
String deviceName(Strings strings) {
  if (!isDesktop) return strings.devicePhone;
  try {
    return Platform.localHostname;
  } on OSError {
    return strings.deviceComputer;
  }
}

/// Large, and in two halves: people read them from one screen to the other.
class Digits extends StatelessWidget {
  const Digits(this.digits, {super.key});

  final String digits;

  @override
  Widget build(BuildContext context) => Center(
    child: Text(
      digits,
      style: const TextStyle(
        fontFamily: 'monospace',
        fontSize: 36,
        fontWeight: FontWeight.w600,
        letterSpacing: 2,
      ),
    ),
  );
}
