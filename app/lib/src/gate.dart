import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import 'journal.dart';
import 'rust/api.dart';
import 'system.dart';

/// Keeps others out of the app while its owner is away, if they have chosen a code. Messages
/// go on arriving, and calls are above it. See ADR 0044.
class Gate extends ChangeNotifier {
  Gate(this._tacita, this._system, {this._now = DateTime.now});

  final Tacita _tacita;
  final System? _system;

  /// Not a [Stopwatch], which stops while a phone sleeps.
  final DateTime Function() _now;

  /// Null if the app is never locked.
  AppLock? lock;
  bool locked = false;

  /// Whether the system can recognise the person, for example by a fingerprint.
  bool recognises = false;

  bool _attended = true;
  bool _recognising = false;
  bool _disposed = false;

  /// When the person was last here.
  late DateTime _seen = _now();
  Timer? _timer;

  /// Before anything is shown: until then nobody knows whether it can be.
  Future<void> open() async {
    lock = await _tacita.appLock();
    locked = lock != null;
    recognises = await _system?.canRecognise() ?? false;
  }

  Future<void> reload() async {
    final read = await _tacita.appLock();
    if (_disposed) return;
    lock = read;
    if (read == null) locked = false;
    touch();
    notifyListeners();
  }

  /// Whether the app is being looked at.
  // ignore: use_setters_to_change_properties, it does more than that.
  void setAttended(bool attended) {
    if (attended == _attended) return;
    _attended = attended;
    // While it was not, the timer may have slept too.
    if (attended) _check();
    if (!attended && !isDesktop) {
      _seen = _now();
      if (lock?.after == 0) close();
    }
  }

  /// The person is using the app. On a phone it is enough that it is on the screen, which
  /// turns off by itself.
  void touch() {
    if (locked) return;
    _seen = _now();
    if (isDesktop && lock != null) {
      _timer ??= Timer(Duration(seconds: lock!.after), _check);
    }
  }

  void _check() {
    _timer?.cancel();
    _timer = null;
    final lock = this.lock;
    if (lock == null || locked || _disposed) return;
    final after = Duration(seconds: lock.after);
    final away = _now().difference(_seen);
    // Negative if someone has changed the clock.
    if (away >= after || away.isNegative) {
      close();
    } else if (isDesktop) {
      _timer = Timer(after - away, _check);
    }
  }

  void close() {
    if (lock == null || locked) return;
    _timer?.cancel();
    _timer = null;
    locked = true;
    notifyListeners();
  }

  void _pass() {
    if (_disposed) return;
    locked = false;
    touch();
    notifyListeners();
  }

  /// Opens the app if this is the code. Returns null if it is.
  Future<CodeAnswer?> tryCode(String code) async {
    final answer = await _tacita.tryAppCode(code: code);
    if (!answer.right) return answer;
    _pass();
    return null;
  }

  /// Lets the system recognise the person.
  Future<void> recognise(String reason) async {
    if (_recognising || !recognises || !(lock?.system ?? false)) return;
    _recognising = true;
    try {
      if (await _system!.recognise(reason) && locked) _pass();
    } on PlatformException catch (error, stack) {
      // There is still the code.
      journal.note(error, stack);
    } finally {
      _recognising = false;
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _timer?.cancel();
    super.dispose();
  }
}
