import 'dart:async';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../badge.dart';
import '../calls.dart';
import '../model.dart';
import '../playback.dart';
import '../player.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';
import '../video.dart';
import 'chats.dart';

/// Puts a call above the whole app, or a reminder of it beside the app's top.
///
/// It is not a screen of the navigator: on a locked phone nothing below it must be reached,
/// and on a computer it also covers the list of chats.
class CallLayer extends StatelessWidget {
  const CallLayer({required this.child, super.key});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final calls = ModelScope.of(context).calls;
    // The app below always has the same place, or it would lose what is being written.
    return Stack(
      children: [
        ExcludeFocus(
          excluding: calls.shown,
          child: ExcludeSemantics(
            excluding: calls.shown,
            child: Column(
              children: [
                if (calls.aside) const _Reminder(),
                Expanded(
                  key: const ValueKey('app'),
                  child: MediaQuery.removePadding(
                    context: context,
                    removeTop: calls.aside,
                    child: child,
                  ),
                ),
              ],
            ),
          ),
        ),
        if (calls.shown) const Positioned.fill(child: CallScreen()),
      ],
    );
  }
}

/// Goes back to a call that has been put aside.
class _Reminder extends StatelessWidget {
  const _Reminder();

  @override
  Widget build(BuildContext context) {
    final model = ModelScope.of(context);
    final colors = Theme.of(context).colorScheme;
    final strings = Strings.of(context);
    final name = chatName(model.chat(model.calls.info!.chat), strings);
    return Material(
      color: colors.primary,
      child: AnnotatedRegion(
        // The time and the battery are drawn above it.
        value: Theme.of(context).brightness == Brightness.light
            ? SystemUiOverlayStyle.light
            : SystemUiOverlayStyle.dark,
        child: InkWell(
          onTap: model.calls.show,
          child: SafeArea(
            bottom: false,
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 12),
              child: Row(
                children: [
                  Icon(Icons.call, size: 18, color: colors.onPrimary),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Text(
                      strings.callOngoing(name),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(color: colors.onPrimary, fontSize: 15),
                    ),
                  ),
                  _Talked(TextStyle(color: colors.onPrimary, fontSize: 15)),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class CallScreen extends StatelessWidget {
  const CallScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final Calls(:info, :video) = ModelScope.of(context).calls;
    if (info?.people != null && video.others.isNotEmpty) {
      return const _GroupCall();
    }
    return switch (video.others[CallVideo.pair]) {
      // Until the first picture there is nothing to look at.
      final other? when !other.size.isEmpty => _VideoCall(other),
      _ => const _VoiceCall(),
    };
  }
}

/// The name in the middle, and nothing else to look at.
class _VoiceCall extends StatelessWidget {
  const _VoiceCall();

  @override
  Widget build(BuildContext context) {
    final calls = ModelScope.of(context).calls;
    return Scaffold(
      body: SafeArea(
        child: Stack(
          children: [
            LayoutBuilder(
              builder: (context, constraints) => SingleChildScrollView(
                child: ConstrainedBox(
                  constraints: BoxConstraints(minHeight: constraints.maxHeight),
                  child: Padding(
                    padding: const EdgeInsets.all(24),
                    child: Column(
                      mainAxisAlignment: MainAxisAlignment.spaceBetween,
                      children: [
                        const _Back(),
                        const Padding(
                          padding: EdgeInsets.symmetric(vertical: 32),
                          child: Column(children: [_About(), _People()]),
                        ),
                        ConstrainedBox(
                          constraints: const BoxConstraints(minHeight: 112),
                          child: calls.active ? _Buttons(calls) : null,
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
            const _OwnPicture(),
          ],
        ),
      ),
    );
  }
}

/// The other person on the whole screen. A tap hides what covers them.
class _VideoCall extends StatefulWidget {
  const _VideoCall(this.other);

  final Shot other;

  @override
  State<_VideoCall> createState() => _VideoCallState();
}

class _VideoCallState extends State<_VideoCall> {
  bool _covered = true;

  @override
  Widget build(BuildContext context) {
    final model = ModelScope.of(context);
    final calls = model.calls;
    final strings = Strings.of(context);
    final name = chatName(model.chat(calls.info!.chat), strings);
    // Something wrong must be seen anyway.
    final covered = _covered || calls.info!.weak;
    return Theme(
      data: darkTheme,
      child: AnnotatedRegion(
        value: SystemUiOverlayStyle.light,
        child: Scaffold(
          backgroundColor: Colors.black,
          body: Stack(
            fit: StackFit.expand,
            children: [
              Semantics(
                label: strings.callTheirPicture(name),
                image: true,
                child: GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTap: () => setState(() => _covered = !_covered),
                  child: LayoutBuilder(
                    builder: (context, constraints) => _Picture(
                      widget.other,
                      fit: _fit(widget.other.size, constraints.biggest),
                    ),
                  ),
                ),
              ),
              if (covered) ...[
                const Align(
                  alignment: Alignment.topCenter,
                  child: _Shade(
                    begin: Alignment.topCenter,
                    end: Alignment.bottomCenter,
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [_Back(), _About(small: true)],
                    ),
                  ),
                ),
                Align(
                  alignment: Alignment.bottomCenter,
                  child: _Shade(
                    begin: Alignment.bottomCenter,
                    end: Alignment.topCenter,
                    child: _Buttons(calls),
                  ),
                ),
              ],
              SafeArea(
                child: Padding(
                  // Below the name.
                  padding: EdgeInsets.only(top: covered ? 128 : 0),
                  child: const _OwnPicture(),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  /// Fills the screen, unless too much of the picture would be lost.
  static BoxFit _fit(Size picture, Size screen) {
    final ratio = picture.aspectRatio / screen.aspectRatio;
    return isDesktop || ratio > 2 || ratio < 0.5
        ? BoxFit.contain
        : BoxFit.cover;
  }
}

/// Everyone who can be seen, in tiles as large as possible. A tap hides the rest.
class _GroupCall extends StatefulWidget {
  const _GroupCall();

  @override
  State<_GroupCall> createState() => _GroupCallState();
}

class _GroupCallState extends State<_GroupCall> {
  bool _covered = true;

  @override
  Widget build(BuildContext context) {
    final calls = ModelScope.of(context).calls;
    final info = calls.info!;
    final people = info.people!;
    final own = calls.video.own;
    final covered = _covered || info.weak;
    return Theme(
      data: darkTheme,
      child: AnnotatedRegion(
        value: SystemUiOverlayStyle.light,
        child: Scaffold(
          backgroundColor: Colors.black,
          body: SafeArea(
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: () => setState(() => _covered = !_covered),
              child: _Speaking(
                builder: (context, speaking) => Column(
                  children: [
                    if (covered) ...[
                      const Padding(
                        padding: EdgeInsets.symmetric(horizontal: 24),
                        child: _Back(),
                      ),
                      const _About(small: true),
                    ],
                    Expanded(
                      child: Padding(
                        padding: const EdgeInsets.all(4),
                        child: _Tiles([
                          for (final person in people)
                            if (calls.video.others[person.id] case final shot?)
                              _Tile(
                                key: ValueKey(person.id),
                                shot: shot,
                                name: person.name,
                                mark: _Mark(person, speaking),
                                speaks: speaking.contains(person.id),
                                paused: person.paused,
                              ),
                          if (own != null)
                            _Tile(
                              key: const ValueKey('own'),
                              shot: own,
                              name: Strings.of(context).callYou,
                            ),
                        ]),
                      ),
                    ),
                    if (covered) ...[
                      _Unseen([
                        for (final person in people)
                          if (!calls.video.others.containsKey(person.id))
                            person,
                      ], speaking),
                      Padding(
                        padding: const EdgeInsets.fromLTRB(24, 8, 24, 16),
                        child: _Buttons(calls),
                      ),
                    ],
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Divides the space among tiles that are as close to a square as it allows.
class _Tiles extends StatelessWidget {
  const _Tiles(this.tiles);

  final List<Widget> tiles;

  /// With how many columns the shortest side of a tile is the longest.
  static int columnsFor(int count, Size space) {
    var best = 1;
    var longest = 0.0;
    for (var columns = 1; columns <= count; columns++) {
      final rows = (count / columns).ceil();
      final side = min(space.width / columns, space.height / rows);
      if (side > longest) (best, longest) = (columns, side);
    }
    return best;
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      final columns = columnsFor(tiles.length, constraints.biggest);
      return Column(
        children: [
          for (var first = 0; first < tiles.length; first += columns)
            Expanded(
              child: Row(
                children: [
                  for (final tile in tiles.skip(first).take(columns))
                    Expanded(child: tile),
                ],
              ),
            ),
        ],
      );
    },
  );
}

/// One person, seen by their camera.
class _Tile extends StatelessWidget {
  const _Tile({
    required this.shot,
    required this.name,
    this.mark,
    this.speaks = false,
    this.paused = false,
    super.key,
  });

  final Shot shot;
  final String name;
  final Widget? mark;
  final bool speaks;
  final bool paused;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final colors = Theme.of(context).colorScheme;
    return Padding(
      padding: const EdgeInsets.all(4),
      child: Container(
        clipBehavior: Clip.antiAlias,
        decoration: BoxDecoration(
          color: Palette.of(context).received,
          borderRadius: BorderRadius.circular(12),
        ),
        foregroundDecoration: BoxDecoration(
          borderRadius: BorderRadius.circular(12),
          border: Border.all(
            color: speaks ? colors.primary : Colors.transparent,
            width: 2,
          ),
        ),
        child: Stack(
          fit: StackFit.expand,
          children: [
            if (paused)
              Center(
                child: Padding(
                  padding: const EdgeInsets.all(8),
                  child: Text(
                    strings.callPaused,
                    textAlign: TextAlign.center,
                    style: TextStyle(color: Palette.of(context).muted),
                  ),
                ),
              )
            else if (!shot.size.isEmpty)
              Semantics(
                label: strings.callTheirPicture(name),
                image: true,
                child: LayoutBuilder(
                  builder: (context, constraints) => _Picture(
                    shot,
                    fit: _VideoCallState._fit(shot.size, constraints.biggest),
                  ),
                ),
              ),
            Align(
              alignment: AlignmentDirectional.bottomStart,
              child: Semantics(
                container: true,
                child: Padding(
                  padding: const EdgeInsets.all(8),
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: const Color(0x99000000),
                      borderRadius: BorderRadius.circular(8),
                    ),
                    child: Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 8,
                        vertical: 4,
                      ),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Flexible(
                            child: Text(
                              name,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(fontSize: 14),
                            ),
                          ),
                          ?mark,
                        ],
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Those whose camera is off, on one line.
class _Unseen extends StatelessWidget {
  const _Unseen(this.people, this.speaking);

  final List<CallPerson> people;
  final Set<String> speaking;

  @override
  Widget build(BuildContext context) => SingleChildScrollView(
    scrollDirection: Axis.horizontal,
    padding: const EdgeInsets.symmetric(horizontal: 16),
    child: Row(
      children: [
        for (final person in people)
          Padding(
            padding: const EdgeInsets.all(8),
            child: Row(
              children: [
                Text(person.name, style: const TextStyle(fontSize: 15)),
                _Mark(person, speaking),
              ],
            ),
          ),
      ],
    ),
  );
}

/// Makes what is written on a picture readable.
class _Shade extends StatelessWidget {
  const _Shade({required this.begin, required this.end, required this.child});

  final Alignment begin;
  final Alignment end;
  final Widget child;

  @override
  Widget build(BuildContext context) => DecoratedBox(
    decoration: BoxDecoration(
      gradient: LinearGradient(
        begin: begin,
        end: end,
        colors: const [Color(0xCC000000), Color(0x99000000), Color(0x00000000)],
        stops: const [0, 0.6, 1],
      ),
    ),
    child: SafeArea(
      top: begin == Alignment.topCenter,
      bottom: begin == Alignment.bottomCenter,
      child: Padding(
        padding: const EdgeInsets.all(24),
        child: SizedBox(
          width: double.infinity,
          child: Center(heightFactor: 1, child: child),
        ),
      ),
    ),
  );
}

/// What this person's camera sees, in a corner.
class _OwnPicture extends StatelessWidget {
  const _OwnPicture();

  @override
  Widget build(BuildContext context) {
    final own = ModelScope.of(context).calls.video.own;
    if (own == null || own.size.isEmpty) return const SizedBox.shrink();
    final box = applyBoxFit(
      BoxFit.contain,
      own.size,
      const Size.square(136),
    ).destination;
    return Align(
      alignment: AlignmentDirectional.topEnd,
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Semantics(
          label: Strings.of(context).callOwnPicture,
          image: true,
          child: ClipRRect(
            borderRadius: BorderRadius.circular(12),
            child: SizedBox.fromSize(
              size: box,
              child: _Picture(own, fit: BoxFit.cover),
            ),
          ),
        ),
      ),
    );
  }
}

class _Picture extends StatelessWidget {
  const _Picture(this.shot, {required this.fit});

  final Shot shot;
  final BoxFit fit;

  @override
  Widget build(BuildContext context) => Transform.flip(
    flipX: shot.front,
    child: VideoFrame(
      VideoTexture(shot.texture, 0),
      width: shot.size.width.round(),
      height: shot.size.height.round(),
      fit: fit,
    ),
  );
}

/// The way back to the chats.
class _Back extends StatelessWidget {
  const _Back();

  @override
  Widget build(BuildContext context) {
    final calls = ModelScope.of(context).calls;
    final strings = Strings.of(context);
    return SizedBox(
      width: double.infinity,
      height: 48,
      child: Align(
        alignment: AlignmentDirectional.centerStart,
        // It must be answered or declined first.
        child: calls.incoming
            ? null
            : TextButton.icon(
                onPressed: () => unawaited(calls.hide()),
                icon: const Icon(Icons.expand_more),
                label: Text(
                  calls.active ? strings.callBack : strings.callClose,
                ),
              ),
      ),
    );
  }
}

/// Who it is, and how it is going.
class _About extends StatelessWidget {
  const _About({this.small = false});

  final bool small;

  @override
  Widget build(BuildContext context) {
    final model = ModelScope.of(context);
    final calls = model.calls;
    final strings = Strings.of(context);
    final theme = Theme.of(context);
    final style = TextStyle(
      color: small ? theme.colorScheme.onSurface : Palette.of(context).muted,
      fontSize: small ? 15 : 17,
    );
    final chat = model.chat(calls.info!.chat);
    final state = _state(calls, strings);
    return Column(
      children: [
        Row(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            Flexible(
              child: Text(
                chatName(chat, strings),
                textAlign: TextAlign.center,
                maxLines: small ? 1 : 2,
                overflow: TextOverflow.ellipsis,
                style: small
                    ? theme.textTheme.titleLarge
                    : theme.textTheme.headlineMedium,
              ),
            ),
            if (chat != null) ChatBadge(chat),
          ],
        ),
        SizedBox(height: small ? 4 : 12),
        if (!small || state.isNotEmpty)
          Semantics(
            liveRegion: true,
            child: Text(
              state,
              textAlign: TextAlign.center,
              style: calls.problem == null && calls.video.trouble == null
                  ? style
                  : style.copyWith(color: theme.colorScheme.error),
            ),
          ),
        const SizedBox(height: 4),
        // Always as high, so that nothing moves.
        SizedBox(height: 24, child: _Talked(style)),
      ],
    );
  }

  static String _state(Calls calls, Strings strings) {
    final info = calls.info!;
    if (calls.problem case final problem?) return explain(problem, strings);
    final trouble = info.phase.over ? null : calls.video.trouble;
    if (trouble != null) {
      return switch (trouble) {
        VideoTrouble.camera => strings.callNoCamera,
        VideoTrouble.oldApp => strings.callOldApp,
        VideoTrouble.oldRelay => strings.callOldRelay,
        VideoTrouble.tooMany => strings.callTooManyCameras,
      };
    }
    return switch (info.phase) {
      CallPhase.reaching => strings.callReaching,
      CallPhase.ringing when info.outgoing => strings.callRinging,
      CallPhase.ringing when info.films => strings.callIncomingVideo,
      CallPhase.ringing when info.people != null => strings.callIncomingGroup,
      CallPhase.ringing => strings.callIncoming,
      CallPhase.talking when info.weak => strings.callWeak,
      CallPhase.talking when calls.muted => strings.callMuted,
      CallPhase.talking when info.people?.isEmpty ?? false => strings.callAlone,
      CallPhase.talking => '',
      CallPhase.hungUp => strings.callEnded,
      CallPhase.unanswered => strings.callNoAnswer,
      CallPhase.declined => strings.callWasDeclined,
      CallPhase.busy => strings.callBusy,
      // It closes at once: they know already.
      CallPhase.elsewhere => strings.callEnded,
      CallPhase.lost => strings.callLost,
      CallPhase.failed => strings.callFailed,
    };
  }
}

/// Who else is in the call of a group.
class _People extends StatelessWidget {
  const _People();

  @override
  Widget build(BuildContext context) {
    final info = ModelScope.of(context).calls.info!;
    final people = info.people ?? const [];
    if (info.phase.over || people.isEmpty) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsets.only(top: 24),
      child: _Speaking(
        builder: (context, speaking) => Column(
          children: [
            for (final person in people)
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 8),
                child: Row(
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: [
                    Flexible(
                      child: Text(
                        person.name,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(fontSize: 17),
                      ),
                    ),
                    _Mark(person, speaking),
                  ],
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// Follows who is speaking in the call of a group.
class _Speaking extends StatefulWidget {
  const _Speaking({required this.builder});

  /// With [CallPerson.id] of each.
  final Widget Function(BuildContext context, Set<String> speaking) builder;

  @override
  State<_Speaking> createState() => _SpeakingState();
}

class _SpeakingState extends State<_Speaking> {
  late final Timer _timer;
  Set<String> _speaking = const {};

  @override
  void initState() {
    super.initState();
    _timer = Timer.periodic(const Duration(milliseconds: 200), (_) {
      final speaking = ModelScope.read(context).calls.speaking;
      if (!setEquals(speaking, _speaking)) setState(() => _speaking = speaking);
    });
  }

  @override
  void dispose() {
    _timer.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.builder(context, _speaking);
}

/// Whether someone is muted, or speaking.
class _Mark extends StatelessWidget {
  const _Mark(this.person, this.speaking);

  final CallPerson person;
  final Set<String> speaking;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return Padding(
      padding: const EdgeInsetsDirectional.only(start: 8),
      // Always as wide, so that the names stay where they are.
      child: SizedBox.square(
        dimension: 20,
        child: person.muted
            ? Icon(
                Icons.mic_off_outlined,
                size: 20,
                color: Palette.of(context).muted,
                semanticLabel: strings.callMuted,
              )
            : speaking.contains(person.id)
            ? Icon(
                Icons.graphic_eq,
                size: 20,
                color: Theme.of(context).colorScheme.primary,
                semanticLabel: strings.callSpeaking,
              )
            : null,
      ),
    );
  }
}

/// How long the call has lasted, if it has been answered.
class _Talked extends StatefulWidget {
  const _Talked(this.style);

  final TextStyle style;

  @override
  State<_Talked> createState() => _TalkedState();
}

class _TalkedState extends State<_Talked> {
  late final Timer _timer;

  @override
  void initState() {
    super.initState();
    _timer = Timer.periodic(
      const Duration(milliseconds: 500),
      (_) => setState(() {}),
    );
  }

  @override
  void dispose() {
    _timer.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final calls = ModelScope.of(context).calls;
    final talked = calls.talked;
    if (calls.info?.phase != CallPhase.talking && talked == Duration.zero) {
      return const SizedBox.shrink();
    }
    return Text(describeDuration(talked), style: widget.style);
  }
}

class _Buttons extends StatelessWidget {
  const _Buttons(this.calls);

  final Calls calls;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    return ConstrainedBox(
      constraints: const BoxConstraints(maxWidth: 400),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          for (final button
              in calls.incoming ? _incoming(strings) : _talking(strings))
            Expanded(child: button),
        ],
      ),
    );
  }

  List<Widget> _incoming(Strings strings) {
    final films = calls.info!.films;
    return [
      _Button(
        icon: Icons.call_end,
        label: strings.callDecline,
        kind: _Kind.end,
        onPressed: calls.hangUp,
      ),
      _Button(
        icon: Icons.call,
        label: films ? strings.callAnswerVoice : strings.callAnswer,
        kind: films ? _Kind.off : _Kind.on,
        onPressed: () => unawaited(calls.answer()),
      ),
      if (films)
        _Button(
          icon: Icons.videocam,
          label: strings.callAnswerVideo,
          kind: _Kind.on,
          onPressed: () => unawaited(calls.answer(video: true)),
        ),
    ];
  }

  List<Widget> _talking(Strings strings) {
    final video = calls.video;
    final group = calls.info!.people != null;
    return [
      _Button(
        icon: calls.muted ? Icons.mic_off : Icons.mic_none,
        label: strings.callMute,
        kind: calls.muted ? _Kind.on : _Kind.off,
        toggled: calls.muted,
        onPressed: () => calls.setMuted(!calls.muted),
      ),
      _Button(
        icon: video.wanted
            ? Icons.videocam_outlined
            : Icons.videocam_off_outlined,
        label: strings.callCamera,
        kind: video.wanted ? _Kind.on : _Kind.off,
        toggled: video.wanted,
        onPressed: video.possible
            ? () => unawaited(video.setWanted(!video.wanted))
            : null,
      ),
      // During a video the voice is loud anyway.
      if (!isDesktop && video.own != null)
        _Button(
          icon: Icons.cameraswitch_outlined,
          label: strings.callTurnCamera,
          kind: _Kind.off,
          onPressed: video.turn,
        )
      else if (!isDesktop && !video.on)
        _Button(
          icon: Icons.volume_up_outlined,
          label: strings.callSpeaker,
          kind: calls.loud ? _Kind.on : _Kind.off,
          toggled: calls.loud,
          onPressed: () => unawaited(calls.setLoud(!calls.loud)),
        ),
      _Button(
        icon: Icons.call_end,
        label: group ? strings.callLeave : strings.callHangUp,
        kind: _Kind.end,
        onPressed: calls.hangUp,
      ),
    ];
  }
}

enum _Kind { off, on, end }

/// A large round button, with its name below.
class _Button extends StatelessWidget {
  const _Button({
    required this.icon,
    required this.label,
    required this.kind,
    required this.onPressed,
    this.toggled,
  });

  final IconData icon;
  final String label;
  final _Kind kind;
  final VoidCallback? onPressed;

  /// For what can be on or off.
  final bool? toggled;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final (back, front) = switch (kind) {
      _Kind.off => (Palette.of(context).received, colors.onSurface),
      _Kind.on => (colors.primary, colors.onPrimary),
      _Kind.end => (colors.error, colors.surface),
    };
    return MergeSemantics(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Semantics(
            toggled: toggled,
            child: IconButton.filled(
              style: IconButton.styleFrom(
                backgroundColor: back,
                foregroundColor: front,
                disabledBackgroundColor: back,
                fixedSize: const Size.square(64),
              ),
              iconSize: 28,
              icon: Icon(icon),
              onPressed: onPressed,
            ),
          ),
          const SizedBox(height: 8),
          Text(
            label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(color: Palette.of(context).muted, fontSize: 14),
          ),
        ],
      ),
    );
  }
}
