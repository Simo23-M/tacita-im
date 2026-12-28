import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import 'journal.dart';
import 'player.dart';
import 'rust/api.dart';
import 'system.dart';
import 'video.dart';

/// What the system does for calls: the microphone, the speaker, the ringtone and what is
/// seen outside of the app. The other side is `Calls.kt` on Android and `calls.cc` on
/// Linux. The sound itself does not pass through here.
class CallDevice {
  static const _channel = MethodChannel('im.tacita.app/calls');

  /// Called when the person has answered, or refused to, outside of the app.
  void listen({
    required VoidCallback onAnswer,
    required VoidCallback onDecline,
  }) => _channel.setMethodCallHandler((call) async {
    switch (call.method) {
      case 'answer':
        onAnswer();
      case 'decline':
        onDecline();
    }
  });

  /// Whether the microphone can be used. Asks the first time.
  Future<bool> allow() async =>
      await _channel.invokeMethod<bool>('allow') ?? false;

  /// Rings. With [notice] it also tells outside of the app who is calling. If it is ringing
  /// already, only the notice can change.
  Future<void> ring(String name, {required bool video, required bool notice}) {
    final strings = systemStrings;
    return _channel.invokeMethod('ring', {
      'name': name.isEmpty ? strings.unnamed : name,
      'video': video,
      'notice': notice,
      // Android has its own texts.
      if (isDesktop) ...{
        'body': video ? strings.callIncomingVideo : strings.callIncoming,
        'answer': strings.callAnswer,
        'decline': strings.callDecline,
      },
    });
  }

  /// A call begins: stops ringing and opens the speaker.
  Future<void> start(String name) => _channel.invokeMethod('start', {
    'name': name.isEmpty ? systemStrings.unnamed : name,
  });

  /// Opens the microphone, and tells whether it could.
  Future<bool> talk() async =>
      await _channel.invokeMethod<bool>('talk') ?? false;

  /// Only for phones, where the voice usually comes out near the ear.
  Future<void> loud(bool on) => _channel.invokeMethod('loud', on);

  /// Whether the device is being looked at, and so is far from the ear: the voice comes out
  /// loud, and the screen stays on.
  Future<void> watch(bool on) => _channel.invokeMethod('watch', on);

  /// The call is over: closes everything.
  Future<void> stop() => _channel.invokeMethod('stop');

  /// Whether a call covers the whole app, so that a locked phone can show it without
  /// revealing the chats.
  Future<void> cover(bool on) => _channel.invokeMethod('cover', on);

  /// Whether the phone is unlocked. Asks the person to do it first.
  Future<bool> unlock() async =>
      await _channel.invokeMethod<bool>('unlock') ?? false;
}

/// What the device is doing for the call.
enum _Stage { none, ringing, started, talking }

/// The call of this moment, joined to the devices and to the screens.
class Calls extends ChangeNotifier {
  Calls(this._tacita, this._system, {required this.nameOf}) {
    _device?.listen(onAnswer: () => unawaited(answer()), onDecline: hangUp);
    video.addListener(_onVideo);
  }

  /// How long the end of a call stays on the screen.
  static const _farewell = Duration(seconds: 3);

  final Tacita _tacita;
  final System? _system;

  /// How this person knows who is on the other side of a chat.
  final String Function(String chat) nameOf;

  late final video = CallVideo(_tacita, _system?.video);

  CallDevice? get _device => _system?.calls;

  /// The call, or the last one if it has ended.
  CallInfo? info;

  /// Why it ended, if something did not work.
  Object? problem;
  bool muted = false;
  bool loud = false;

  bool _shown = false;
  bool _attended = true;
  bool _visible = true;

  /// The next call to start is a video call.
  bool _withVideo = false;
  bool _watched = false;
  bool _answered = false;
  bool _leaving = false;
  bool _disposed = false;
  _Stage _stage = _Stage.none;
  Timer? _hiding;

  /// When [info] was read, to know how long they have been talking since.
  final _read = Stopwatch();

  /// Changes are followed one at a time, in order.
  Future<void> _work = Future.value();

  /// Whether there is a call.
  bool get active => info != null && !info!.phase.over;

  /// Whether the call covers the app.
  bool get shown => _shown;

  /// Whether there is a call that the person has put aside to use the app.
  bool get aside => active && !_shown && !_leaving;

  /// Whether this device is ringing.
  bool get incoming => active && _wantsRing(info!);

  /// Who is speaking in the call of a group, as in [CallPerson.id].
  Set<String> get speaking => _tacita.speaking().toSet();

  Duration get talked =>
      Duration(seconds: info?.talked ?? 0) +
      (info?.phase == CallPhase.talking ? _read.elapsed : Duration.zero);

  /// Someone has started or stopped looking at the app.
  void setAttended(bool attended) {
    if (attended == _attended) return;
    _attended = attended;
    if (_stage == _Stage.ringing) unawaited(_do(_ring));
  }

  /// The app has appeared on the screen or left it. A camera must not go on behind it.
  void setVisible(bool visible) {
    _visible = visible;
    _followVideo();
  }

  void _followVideo() => video.follow(info, visible: _shown && _visible);

  void _onVideo() {
    if (_disposed) return;
    notifyListeners();
    if (video.on == _watched) return;
    _watched = video.on;
    unawaited(_do(() async => _device?.watch(_watched)));
  }

  /// Calls the person of a chat, or enters the call of a group. Fails if it cannot start at all, also because there is
  /// already a call. Without a camera a video call becomes the usual one.
  Future<void> start(String chat, {bool video = false}) async {
    if (!(await _device?.allow() ?? false)) throw MediaProblem.noMicrophone;
    if (video && !await this.video.allow()) throw MediaProblem.noCamera;
    _withVideo = video;
    await _tacita.startCall(chat: chat, video: video);
  }

  /// With `video` the other person sees this one too.
  Future<void> answer({bool video = false}) async {
    if (!incoming) return;
    final asked = info;
    final allowed = await _device!.allow();
    // They may have given up while Android was asking.
    if (!incoming || info!.chat != asked!.chat) return;
    if (!allowed) {
      problem = MediaProblem.noMicrophone;
      return _hangUp();
    }
    _answered = true;
    // Before the microphone opens: Android wants to see that it starts from a screen.
    await _do(() => _setStage(_Stage.started, asked.chat));
    await _tacita.answerCall();
    if (video) await this.video.setWanted(true);
  }

  /// Ends the call, or declines it. The person knows already, so nothing more is shown.
  void hangUp() {
    if (!active) return;
    _leaving = true;
    _setShown(false);
    unawaited(_hangUp());
  }

  Future<void> _hangUp() => _tacita.hangUp();

  void setMuted(bool on) {
    muted = on;
    unawaited(_tacita.muteCall(muted: on));
    notifyListeners();
  }

  Future<void> setLoud(bool on) async {
    loud = on;
    notifyListeners();
    await _device?.loud(on);
  }

  /// Goes back to the app during a call, or after it. A locked phone must be unlocked.
  Future<void> hide() async {
    if (active && !(await _device?.unlock() ?? true)) return;
    _setShown(false);
  }

  void show() => _setShown(active);

  /// Reads the call again, after the core has reported a change.
  Future<void> update() => _do(() async {
    final CallInfo? next;
    try {
      next = await _tacita.currentCall();
    } on Problem {
      // The storage is failing, and the banner says so. The next change tries again.
      return;
    }
    if (_disposed) return;
    final begins =
        next != null && !next.phase.over && _isNew(next, before: info);
    if (begins) {
      // Usually it has been closed long ago.
      await _setStage(_Stage.none, '');
      if (_disposed) return;
      muted = false;
      loud = false;
      _answered = false;
      _leaving = false;
      problem = null;
      video.begin(films: next.outgoing && _withVideo);
    }
    info = next;
    _read
      ..reset()
      ..start();
    if (begins) _setShown(true);
    _followVideo();
    if (next == null || next.phase.over) return _end(next);
    notifyListeners();
    if (next.phase == CallPhase.talking) {
      await _setStage(_Stage.started, next.chat);
      await _setStage(_Stage.talking, next.chat);
    } else if (_wantsRing(next)) {
      await _setStage(_Stage.ringing, next.chat);
    } else {
      await _setStage(_Stage.started, next.chat);
    }
  });

  static bool _isNew(CallInfo call, {required CallInfo? before}) =>
      before == null ||
      before.phase.over ||
      before.chat != call.chat ||
      // When both call each other, one of the two calls becomes the other.
      (before.outgoing != call.outgoing || before.phase == CallPhase.talking) &&
          call.phase != CallPhase.talking;

  bool _wantsRing(CallInfo call) =>
      !call.outgoing && call.phase == CallPhase.ringing && !_answered;

  Future<void> _end(CallInfo? call) async {
    _read.stop();
    problem ??= call?.problem;
    if (problem case final problem?) journal.note(problem);
    _answered = false;
    // Whoever did not answer finds it in the chat.
    final silent = call == null || (!call.outgoing && call.talked == 0);
    if (silent && problem == null) {
      _setShown(false);
    } else if (_shown) {
      unawaited(_device?.cover(false));
      if (problem == null) {
        _hiding = Timer(_farewell, () => _setShown(false));
      }
    }
    notifyListeners();
    await _setStage(_Stage.none, '');
  }

  Future<void> _setStage(_Stage stage, String chat) async {
    final late = stage == _Stage.started && _stage == _Stage.talking;
    if (stage == _stage || late) return;
    _stage = stage;
    final device = _device;
    if (device == null) return;
    switch (stage) {
      case _Stage.none:
        await device.stop();
      case _Stage.ringing:
        await _ring();
      case _Stage.started:
        // One thing at a time is heard.
        await _system!.player.stop();
        await _system.recorder.finish();
        await device.start(nameOf(chat));
      case _Stage.talking:
        if (await device.talk()) return;
        problem = MediaProblem.noMicrophone;
        await _hangUp();
    }
  }

  Future<void> _ring() async {
    if (_stage != _Stage.ringing) return;
    await _device?.ring(
      nameOf(info!.chat),
      video: info!.films,
      notice: !_attended,
    );
  }

  void _setShown(bool shown) {
    _hiding?.cancel();
    _hiding = null;
    if (shown == _shown || _disposed) return;
    _shown = shown;
    unawaited(_device?.cover(shown));
    _followVideo();
    notifyListeners();
  }

  Future<void> _do(Future<void> Function() change) => _work = _work.then((
    _,
  ) async {
    if (_disposed) return;
    try {
      await change();
    } catch (error, stack) {
      // If the ringtone cannot be played one can still answer.
      FlutterError.reportError(
        FlutterErrorDetails(exception: error, stack: stack, library: 'tacita'),
      );
    }
  });

  @override
  void dispose() {
    _disposed = true;
    _hiding?.cancel();
    video.dispose();
    super.dispose();
  }
}

extension CallPhases on CallPhase {
  bool get over => switch (this) {
    CallPhase.reaching || CallPhase.ringing || CallPhase.talking => false,
    _ => true,
  };
}

extension PastCalls on ChatMessage {
  /// Whether it is a call that this device's owner did not answer.
  bool get isMissedCall =>
      !outgoing &&
      (call?.outcome == CallOutcome.unanswered || groupCall?.talked == 0);
}

/// For what is shown outside of the app.
Strings get systemStrings => lookupStrings(
  basicLocaleListResolution(
    PlatformDispatcher.instance.locales,
    Strings.supportedLocales,
  ),
);
