import 'dart:async';

import 'package:flutter/services.dart';
import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../file_view.dart';
import '../gate.dart';
import '../lasting.dart';
import '../layout.dart';
import '../model.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';

/// Puts the request for the code in the place of the whole app. Calls are above it.
class LockLayer extends StatefulWidget {
  const LockLayer({required this.child, super.key});

  final Widget child;

  @override
  State<LockLayer> createState() => _LockLayerState();
}

class _LockLayerState extends State<LockLayer> {
  late Gate _gate;

  @override
  void initState() {
    super.initState();
    _gate = ModelScope.read(context).gate;
    HardwareKeyboard.instance.addHandler(_onKey);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _gate = ModelScope.of(context).gate;
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_onKey);
    super.dispose();
  }

  bool _onKey(KeyEvent event) {
    _gate.touch();
    return false;
  }

  @override
  Widget build(BuildContext context) {
    final locked = _gate.locked;
    // What is below keeps its place, or it would lose what is being written.
    return Listener(
      behavior: HitTestBehavior.translucent,
      onPointerDown: (_) => _gate.touch(),
      onPointerHover: (_) => _gate.touch(),
      onPointerSignal: (_) => _gate.touch(),
      child: Stack(
        // What is below takes no space while it is hidden.
        fit: StackFit.expand,
        children: [
          Offstage(
            offstage: locked,
            child: ExcludeFocus(excluding: locked, child: widget.child),
          ),
          if (locked)
            // The app's own navigator is below. This one gives what a text field needs.
            HeroControllerScope.none(
              child: Navigator(
                onGenerateRoute: (_) => PageRouteBuilder<void>(
                  pageBuilder: (_, _, _) => const _Locked(),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _Locked extends StatefulWidget {
  const _Locked();

  @override
  State<_Locked> createState() => _LockedState();
}

class _LockedState extends State<_Locked> {
  final _code = TextEditingController();
  final _focus = FocusNode();
  late final AppLifecycleListener _lifecycle;
  String? _wrong;
  bool _trying = false;

  @override
  void initState() {
    super.initState();
    // Also when they come back to the app, and not only the first time.
    _lifecycle = AppLifecycleListener(onShow: _recognise);
    WidgetsBinding.instance.addPostFrameCallback((_) => _recognise());
  }

  void _recognise() {
    final state = WidgetsBinding.instance.lifecycleState;
    if (!mounted || state != null && state != AppLifecycleState.resumed) {
      // The system refuses to ask for an app that is not on the screen yet.
      if (state != AppLifecycleState.inactive) return;
    }
    final reason = Strings.of(context).lockOpen;
    unawaited(ModelScope.read(context).gate.recognise(reason));
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    _code.dispose();
    _focus.dispose();
    super.dispose();
  }

  Future<void> _open() async {
    if (_trying || _code.text.isEmpty) return;
    final gate = ModelScope.read(context).gate;
    final strings = Strings.of(context);
    setState(() => _trying = true);
    String? wrong;
    try {
      final answer = await gate.tryCode(_code.text);
      if (answer != null) wrong = describeAnswer(answer, strings);
    } catch (error) {
      wrong = explain(error, strings);
    }
    if (!mounted) return;
    _code.clear();
    setState(() {
      _trying = false;
      _wrong = wrong;
    });
    _focus.requestFocus();
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final gate = ModelScope.of(context).gate;
    return Scaffold(
      body: SafeArea(
        child: Center(
          child: SingleChildScrollView(
            padding: const EdgeInsets.all(24),
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 280),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Icon(
                    Icons.lock_outline,
                    size: 32,
                    color: Palette.of(context).muted,
                  ),
                  const SizedBox(height: 16),
                  Text(
                    strings.lockLocked,
                    style: Theme.of(context).textTheme.titleMedium,
                  ),
                  const SizedBox(height: 24),
                  CodeField(
                    controller: _code,
                    focusNode: _focus,
                    label: strings.lockCode,
                    wrong: _wrong,
                    onSubmitted: _open,
                  ),
                  const SizedBox(height: 16),
                  SizedBox(
                    width: double.infinity,
                    child: FilledButton(
                      onPressed: _trying ? null : () => unawaited(_open()),
                      child: Text(strings.lockOpen),
                    ),
                  ),
                  if (gate.recognises && (gate.lock?.system ?? false)) ...[
                    const SizedBox(height: 16),
                    IconButton(
                      tooltip: strings.lockSystem,
                      iconSize: 40,
                      icon: const Icon(Icons.fingerprint),
                      onPressed: _recognise,
                    ),
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Why a code has not opened.
String describeAnswer(CodeAnswer answer, Strings strings) =>
    switch (answer.waitUntil) {
      null => strings.lockWrong,
      final until => strings.lockWait(
        DateFormat.Hms(strings.localeName)
            .format(DateTime.fromMillisecondsSinceEpoch(until * 1000)),
      ),
    };

/// Where to write the code. What is written is not shown.
class CodeField extends StatelessWidget {
  const CodeField({
    required this.controller,
    required this.label,
    required this.onSubmitted,
    this.focusNode,
    this.wrong,
    this.autofocus = true,
    super.key,
  });

  final TextEditingController controller;
  final String label;
  final Future<void> Function() onSubmitted;
  final FocusNode? focusNode;
  final String? wrong;
  final bool autofocus;

  @override
  Widget build(BuildContext context) => TextField(
    controller: controller,
    focusNode: focusNode,
    autofocus: autofocus,
    obscureText: true,
    enableSuggestions: false,
    autocorrect: false,
    enableIMEPersonalizedLearning: false,
    keyboardType: TextInputType.number,
    inputFormatters: [
      FilteringTextInputFormatter.digitsOnly,
      LengthLimitingTextInputFormatter(32),
    ],
    onSubmitted: (_) => unawaited(onSubmitted()),
    decoration: InputDecoration(
      labelText: label,
      errorText: wrong,
      errorMaxLines: 3,
    ),
  );
}

/// When the app locks, and what opens it.
class AppLockScreen extends StatelessWidget {
  const AppLockScreen({super.key});

  /// In seconds. On a phone the app is left often, and on a computer hardly ever.
  static List<int> get _choices => [
    if (!isDesktop) 0,
    for (final minutes in [1, 5, 15, 60]) minutes * 60,
  ];

  static String _describe(int after, Strings strings) => after == 0
      ? strings.lockAtOnce
      : strings.lockAfter(describeLasting(after, strings));

  Future<void> _change(BuildContext context, AppLock lock) async {
    final model = ModelScope.read(context);
    await attempt(context, () => model.tacita.setAppLock(lock: lock));
    await model.gate.reload();
  }

  Future<void> _choose(BuildContext context, AppLock lock) async {
    final strings = Strings.of(context);
    final after = await showDialog<int>(
      context: context,
      builder: (context) => SimpleDialog(
        title: Text(strings.lockWhen),
        children: [
          for (final after in _choices)
            SimpleDialogOption(
              onPressed: () => Navigator.pop(context, after),
              child: Text(_describe(after, strings)),
            ),
        ],
      ),
    );
    if (after == null || !context.mounted) return;
    await _change(context, AppLock(after: after, system: lock.system));
  }

  /// Asks for a new code, and for the one before if there is one.
  Future<void> _setCode(BuildContext context, AppLock? lock) async {
    final gate = ModelScope.read(context).gate;
    final wanted =
        lock ??
        AppLock(after: isDesktop ? 5 * 60 : 60, system: gate.recognises);
    await showDialog<void>(
      context: context,
      builder: (_) => _CodeDialog(
        old: lock != null,
        change: (tacita, code) => tacita.setAppCode(code: code!, lock: wanted),
      ),
    );
    await gate.reload();
  }

  Future<void> _remove(BuildContext context) async {
    final gate = ModelScope.read(context).gate;
    await showDialog<void>(
      context: context,
      builder: (_) => _CodeDialog(
        old: true,
        create: false,
        change: (tacita, _) => tacita.removeAppLock(),
      ),
    );
    await gate.reload();
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final gate = ModelScope.of(context).gate;
    final lock = gate.lock;
    final muted = TextStyle(color: Palette.of(context).muted);
    return Scaffold(
      appBar: AppBar(title: Text(strings.lockTitle)),
      body: SafeArea(
        child: PageList(
          children: [
            Text(strings.lockBody),
            const SizedBox(height: 16),
            Text(strings.lockLimits, style: muted),
            const SizedBox(height: 24),
            if (lock == null)
              Align(
                alignment: AlignmentDirectional.centerStart,
                child: FilledButton(
                  onPressed: () => unawaited(_setCode(context, null)),
                  child: Text(strings.lockChoose),
                ),
              )
            else ...[
              ListTile(
                contentPadding: EdgeInsets.zero,
                title: Text(strings.lockWhen),
                subtitle: Text(_describe(lock.after, strings), style: muted),
                onTap: () => unawaited(_choose(context, lock)),
              ),
              if (gate.recognises)
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  title: Text(strings.lockSystem),
                  subtitle: Text(strings.lockSystemHelp, style: muted),
                  value: lock.system,
                  onChanged: (on) => unawaited(
                    _change(context, AppLock(after: lock.after, system: on)),
                  ),
                ),
              const SizedBox(height: 16),
              Wrap(
                spacing: 12,
                runSpacing: 12,
                children: [
                  FilledButton(
                    onPressed: gate.close,
                    child: Text(strings.lockNow),
                  ),
                  OutlinedButton(
                    onPressed: () => unawaited(_setCode(context, lock)),
                    child: Text(strings.lockChange),
                  ),
                  OutlinedButton(
                    onPressed: () => unawaited(_remove(context)),
                    child: Text(strings.lockRemove),
                  ),
                ],
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// Asks for the code in use, for a new one, or for both.
class _CodeDialog extends StatefulWidget {
  const _CodeDialog({
    required this.old,
    required this.change,
    this.create = true,
  });

  final bool old;
  final bool create;

  /// Called with the new code, if there is one, once the old one is right.
  final Future<void> Function(Tacita, String?) change;

  @override
  State<_CodeDialog> createState() => _CodeDialogState();
}

class _CodeDialogState extends State<_CodeDialog> {
  final _old = TextEditingController();
  final _new = TextEditingController();
  final _again = TextEditingController();
  String? _wrongOld;
  String? _wrongNew;
  bool _working = false;

  @override
  void dispose() {
    for (final field in [_old, _new, _again]) {
      field.dispose();
    }
    super.dispose();
  }

  Future<void> _save() async {
    if (_working) return;
    final tacita = ModelScope.read(context).tacita;
    final strings = Strings.of(context);
    if (widget.create && _new.text != _again.text) {
      return setState(() {
        _wrongOld = null;
        _wrongNew = strings.lockDifferent;
      });
    }
    setState(() => _working = true);
    String? wrongOld;
    String? wrongNew;
    try {
      // First, so that a wrong new code does not cost an attempt.
      if (widget.create && _new.text.length < 4) throw Problem.invalidCode;
      final answer = widget.old
          ? await tacita.tryAppCode(code: _old.text)
          : null;
      if (answer != null && !answer.right) {
        wrongOld = describeAnswer(answer, strings);
      } else {
        await widget.change(tacita, widget.create ? _new.text : null);
        if (mounted) Navigator.of(context).pop();
        return;
      }
    } catch (error) {
      widget.create
          ? wrongNew = explain(error, strings)
          : wrongOld = explain(error, strings);
    }
    if (!mounted) return;
    setState(() {
      _working = false;
      _wrongOld = wrongOld;
      _wrongNew = wrongNew;
    });
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return AlertDialog(
      title: Text(widget.create ? strings.lockChoose : strings.lockRemove),
      scrollable: true,
      content: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (widget.old)
            CodeField(
              controller: _old,
              label: widget.create ? strings.lockOld : strings.lockCode,
              wrong: _wrongOld,
              onSubmitted: _save,
            ),
          if (widget.create) ...[
            if (widget.old) const SizedBox(height: 16),
            CodeField(
              controller: _new,
              label: strings.lockNew,
              autofocus: !widget.old,
              onSubmitted: _save,
            ),
            const SizedBox(height: 16),
            CodeField(
              controller: _again,
              label: strings.lockAgain,
              wrong: _wrongNew,
              autofocus: false,
              onSubmitted: _save,
            ),
          ],
        ],
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: Text(strings.cancel),
        ),
        TextButton(
          onPressed: _working ? null : () => unawaited(_save()),
          child: Text(widget.create ? strings.save : strings.lockRemove),
        ),
      ],
    );
  }
}
