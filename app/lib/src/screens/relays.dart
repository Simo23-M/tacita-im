import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../confirm.dart';
import '../file_view.dart';
import '../layout.dart';
import '../model.dart';
import '../rust/api.dart';
import '../theme.dart';
import 'new_chat.dart';

/// The relays to propose for new chats. Those in use never depend on this list.
class RelaysScreen extends StatefulWidget {
  const RelaysScreen({super.key});

  @override
  State<RelaysScreen> createState() => _RelaysScreenState();
}

class _RelaysScreenState extends State<RelaysScreen> with Submitting {
  final _address = TextEditingController();
  List<KnownRelay>? _relays;
  GlobalRelay? _global;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_relays == null) unawaited(_load(ModelScope.of(context)));
  }

  @override
  void dispose() {
    _address.dispose();
    super.dispose();
  }

  Future<void> _load(AppModel model) async {
    try {
      final relays = await model.tacita.relays();
      final global = await model.tacita.globalRelay();
      if (!mounted) return;
      setState(() {
        _relays = relays;
        _global = global;
      });
    } on Problem {
      // The banner of the chats says that they cannot be read.
    }
  }

  Future<void> _add() => submit((model) async {
    await model.tacita.addRelay(relay: _address.text);
    _address.clear();
    await _load(model);
  });

  Future<void> _change(Future<void> Function(Tacita) change) async {
    final model = ModelScope.read(context);
    await attempt(context, () => change(model.tacita));
    await _load(model);
  }

  Future<void> _chooseGlobal() async {
    final model = ModelScope.read(context);
    await Navigator.of(
      context,
    ).push(MaterialPageRoute<void>(builder: (_) => const GlobalRelayScreen()));
    if (mounted) await _load(model);
  }

  Future<void> _remove(KnownRelay relay) async {
    final strings = Strings.of(context);
    final confirmed = await confirm(
      context,
      title: strings.relayRemoveTitle(relay.host),
      body: strings.relayRemoveBody,
      action: strings.remove,
    );
    if (!confirmed || !mounted) return;
    await _change((tacita) => tacita.removeRelay(relay: relay.address));
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    final relays = _relays ?? const [];
    return Scaffold(
      appBar: AppBar(title: Text(strings.relays)),
      body: SafeArea(
        child: PageList(
          children: [
            Text(strings.relaysBody, style: muted),
            const SizedBox(height: 16),
            RadioGroup<String>(
              groupValue: relays.firstOrNull?.address,
              onChanged: (address) => unawaited(
                _change((tacita) => tacita.preferRelay(relay: address!)),
              ),
              child: Column(
                children: [
                  for (final (index, relay) in relays.indexed)
                    RadioListTile<String>(
                      contentPadding: EdgeInsets.zero,
                      value: relay.address,
                      title: Text(relay.host),
                      subtitle: Text(
                        [
                          if (index == 0) strings.relayPreferred,
                          if (relay.global) ...[
                            relay.address.split('@').last,
                            strings.relayGlobal,
                          ],
                          strings.relayChats(relay.chats),
                        ].join(' · '),
                        style: muted,
                      ),
                      secondary: relay.global
                          ? null
                          : IconButton(
                              tooltip: strings.relayRemove(relay.host),
                              icon: const Icon(Icons.close),
                              onPressed: () => unawaited(_remove(relay)),
                            ),
                    ),
                ],
              ),
            ),
            const SizedBox(height: 24),
            RelayAddressField(_address, label: strings.relayAdd),
            const SizedBox(height: 16),
            ValueListenableBuilder(
              valueListenable: _address,
              builder: (context, address, _) => FilledButton(
                onPressed: busy || address.text.trim().isEmpty ? null : _add,
                child: Text(busy ? strings.connecting : strings.add),
              ),
            ),
            problemText,
            if (_global case GlobalRelay(:final address, fixed: false)) ...[
              const SizedBox(height: 24),
              ListTile(
                contentPadding: EdgeInsets.zero,
                title: Text(strings.globalRelay),
                subtitle: Text(
                  address?.split('@').last ?? strings.globalNone,
                  style: muted,
                ),
                trailing: const Icon(Icons.chevron_right),
                onTap: () => unawaited(_chooseGlobal()),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// Where people register. It is here until Tacita has one of its own: see ADR 0041.
class GlobalRelayScreen extends StatefulWidget {
  const GlobalRelayScreen({super.key});

  @override
  State<GlobalRelayScreen> createState() => _GlobalRelayScreenState();
}

class _GlobalRelayScreenState extends State<GlobalRelayScreen> with Submitting {
  final _address = TextEditingController();
  GlobalRelay? _global;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_global == null) unawaited(_load(ModelScope.of(context).tacita));
  }

  @override
  void dispose() {
    _address.dispose();
    super.dispose();
  }

  Future<void> _load(Tacita tacita) async {
    try {
      final global = await tacita.globalRelay();
      if (!mounted) return;
      setState(() => _global = global);
      if (_address.text.isEmpty) _address.text = global.address ?? '';
    } on Problem {
      // The banner of the chats says that they cannot be read.
    }
  }

  Future<void> _choose(String? address) => submit((model) async {
    await model.tacita.setGlobalRelay(address: address);
    await model.reload();
    if (!mounted) return;
    // Behind there may now be the screen that creates the user.
    if (model.mustRegister) {
      Navigator.of(context).popUntil((it) => it.isFirst);
    } else {
      Navigator.of(context).pop();
    }
  });

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = TextStyle(color: Palette.of(context).muted);
    final current = _global?.address;
    return Scaffold(
      appBar: AppBar(title: Text(strings.globalRelay)),
      body: SafeArea(
        child: PageList(
          children: [
            Text(strings.globalBody, style: muted),
            const SizedBox(height: 24),
            RelayAddressField(_address, label: strings.relayLabel),
            if (current != null) ...[
              const SizedBox(height: 12),
              Text(strings.globalChange, style: muted),
            ],
            const SizedBox(height: 24),
            ValueListenableBuilder(
              valueListenable: _address,
              builder: (context, address, _) {
                final text = address.text.trim();
                return FilledButton(
                  onPressed: busy || text.isEmpty || text == current
                      ? null
                      : () => _choose(text),
                  child: Text(busy ? strings.connecting : strings.globalUse),
                );
              },
            ),
            if (current != null) ...[
              const SizedBox(height: 12),
              OutlinedButton(
                onPressed: busy ? null : () => _choose(null),
                child: Text(strings.globalWithout),
              ),
            ],
            problemText,
          ],
        ),
      ),
    );
  }
}

/// Where a new chat, group or ID will be: one of the relays that this device knows, or
/// another to write. Puts the address in [controller].
class RelayField extends StatefulWidget {
  const RelayField(this.controller, {super.key});

  final TextEditingController controller;

  @override
  State<RelayField> createState() => _RelayFieldState();
}

class _RelayFieldState extends State<RelayField> {
  /// Stands for one that is not in the list.
  static const _other = '';

  bool _asked = false;
  List<KnownRelay> _relays = const [];
  String _chosen = _other;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_asked) return;
    _asked = true;
    unawaited(_load(ModelScope.of(context).tacita));
  }

  Future<void> _load(Tacita tacita) async {
    try {
      final relays = await tacita.relays();
      if (!mounted || relays.isEmpty) return;
      setState(() => _relays = relays);
      if (widget.controller.text.isEmpty) _choose(relays.first.address);
    } on Problem {
      // Only a convenience: the address can be written.
    }
  }

  void _choose(String address) {
    setState(() => _chosen = address);
    widget.controller.text = address;
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    if (_relays.isEmpty) {
      return RelayAddressField(widget.controller, label: strings.relayLabel);
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Label(strings.relay),
        RadioGroup<String>(
          groupValue: _chosen,
          onChanged: (address) => _choose(address!),
          child: Column(
            children: [
              for (final (address, name) in [
                for (final relay in _relays) (relay.address, relay.host),
                (_other, strings.relayOther),
              ])
                RadioListTile<String>(
                  contentPadding: EdgeInsets.zero,
                  visualDensity: VisualDensity.compact,
                  value: address,
                  title: Text(name),
                ),
            ],
          ),
        ),
        if (_chosen == _other) ...[
          const SizedBox(height: 12),
          RelayAddressField(widget.controller, label: strings.relayLabel),
        ],
      ],
    );
  }
}

class RelayAddressField extends StatelessWidget {
  const RelayAddressField(this.controller, {required this.label, super.key});

  final TextEditingController controller;
  final String label;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      Label(label),
      TextField(
        controller: controller,
        autocorrect: false,
        enableSuggestions: false,
        enableIMEPersonalizedLearning: false,
        keyboardType: TextInputType.multiline,
        minLines: 2,
        maxLines: 4,
        style: const TextStyle(fontFamily: 'monospace', fontSize: 14),
        decoration: InputDecoration(helperText: Strings.of(context).relayHelp),
      ),
    ],
  );
}
