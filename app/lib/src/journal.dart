import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:intl/intl.dart';

import 'player.dart';
import 'rust/api.dart';

/// What has gone wrong since the app started, for whoever wants to report it.
///
/// Only in memory, and only what kind of thing it was: an error can carry the text of a
/// message or the name of a person, so what it says is never kept.
class Journal {
  /// The oldest are forgotten.
  static const _most = 20;

  /// The code of this app, which is what matters in a long list.
  static final _ours = RegExp(r'package:tacita/[^ )]+');

  final _entries = <_Entry>[];

  /// Where the core has stopped by mistake, if there is a core.
  List<String> Function()? core;

  /// Goes on also after an error that nobody caught, which it notes.
  void listen() {
    final before = FlutterError.onError;
    FlutterError.onError = (details) {
      note(details.exception, details.stack);
      before?.call(details);
    };
    PlatformDispatcher.instance.onError = (error, stack) {
      note(error, stack);
      FlutterError.dumpErrorToConsole(
        FlutterErrorDetails(exception: error, stack: stack, library: 'tacita'),
      );
      return true;
    };
  }

  void note(Object error, [StackTrace? stack]) {
    final places = _ours.allMatches('${stack ?? ''}').take(4);
    final what = [
      _kind(error),
      for (final place in places) '  ${place[0]}',
    ].join('\n');
    if (_entries.lastOrNull case final last? when last.what == what) {
      last.times++;
      return;
    }
    _entries.add(_Entry(DateTime.now(), what));
    if (_entries.length > _most) _entries.removeAt(0);
  }

  /// What went wrong in the core, and then here, the most recent first.
  List<String> get entries => [
    ...?core?.call(),
    for (final entry in _entries.reversed) entry.toString(),
  ];

  void clear() => _entries.clear();

  static String _kind(Object error) => switch (error) {
    Problem() || MediaProblem() => '$error',
    // Chosen by the programmers, never by the people.
    PlatformException(:final code) => 'PlatformException $code',
    _ => '${error.runtimeType}',
  };
}

class _Entry {
  _Entry(this.time, this.what);

  final DateTime time;
  final String what;
  int times = 1;

  @override
  String toString() => [
    DateFormat('HH:mm').format(time),
    if (times > 1) '×$times',
    what,
  ].join(' ');
}

/// One for the whole app, because errors can come from anywhere.
final journal = Journal();
