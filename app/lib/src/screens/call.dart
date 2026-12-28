import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../badge.dart';
import '../calls.dart';
import '../model.dart';
import '../playback.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';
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
    final model = ModelScope.of(context);
    final calls = model.calls;
    final strings = Strings.of(context);
    final palette = Palette.of(context);
    final info = calls.info!;
    final chat = model.chat(info.chat);
    return Scaffold(
      body: SafeArea(
        child: LayoutBuilder(
          builder: (context, constraints) => SingleChildScrollView(
            child: ConstrainedBox(
              constraints: BoxConstraints(minHeight: constraints.maxHeight),
              child: Padding(
                padding: const EdgeInsets.all(24),
                child: Column(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  children: [
                    SizedBox(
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
                                  calls.active
                                      ? strings.callBack
                                      : strings.callClose,
                                ),
                              ),
                      ),
                    ),
                    Padding(
                      padding: const EdgeInsets.symmetric(vertical: 32),
                      child: Column(
                        children: [
                          Row(
                            mainAxisAlignment: MainAxisAlignment.center,
                            children: [
                              Flexible(
                                child: Text(
                                  chatName(chat, strings),
                                  textAlign: TextAlign.center,
                                  maxLines: 2,
                                  overflow: TextOverflow.ellipsis,
                                  style: Theme.of(context)
                                      .textTheme
                                      .headlineMedium,
                                ),
                              ),
                              if (chat != null) ChatBadge(chat),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Semantics(
                            liveRegion: true,
                            child: Text(
                              _state(calls, info, strings),
                              textAlign: TextAlign.center,
                              style: TextStyle(
                                color: calls.problem == null
                                    ? palette.muted
                                    : Theme.of(context).colorScheme.error,
                                fontSize: 17,
                              ),
                            ),
                          ),
                          const SizedBox(height: 4),
                          // Always as high, so that nothing moves.
                          SizedBox(
                            height: 24,
                            child: _Talked(
                              TextStyle(color: palette.muted, fontSize: 17),
                            ),
                          ),
                        ],
                      ),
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
      ),
    );
  }

  static String _state(Calls calls, CallInfo info, Strings strings) {
    if (calls.problem case final problem?) return explain(problem, strings);
    return switch (info.phase) {
      CallPhase.reaching => strings.callReaching,
      CallPhase.ringing when info.outgoing => strings.callRinging,
      CallPhase.ringing => strings.callIncoming,
      CallPhase.talking when info.weak => strings.callWeak,
      CallPhase.talking when calls.muted => strings.callMuted,
      CallPhase.talking => '',
      CallPhase.hungUp => strings.callEnded,
      CallPhase.unanswered => strings.callNoAnswer,
      CallPhase.declined => strings.callWasDeclined,
      CallPhase.busy => strings.callBusy,
      CallPhase.lost => strings.callLost,
      CallPhase.failed => strings.callFailed,
    };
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
      constraints: const BoxConstraints(maxWidth: 360),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          for (final button
              in calls.incoming
                  ? [
                      _Button(
                        icon: Icons.call_end,
                        label: strings.callDecline,
                        kind: _Kind.end,
                        onPressed: calls.hangUp,
                      ),
                      _Button(
                        icon: Icons.call,
                        label: strings.callAnswer,
                        kind: _Kind.on,
                        onPressed: () => unawaited(calls.answer()),
                      ),
                    ]
                  : [
                      _Button(
                        icon: calls.muted ? Icons.mic_off : Icons.mic_none,
                        label: strings.callMute,
                        kind: calls.muted ? _Kind.on : _Kind.off,
                        toggled: calls.muted,
                        onPressed: () => calls.setMuted(!calls.muted),
                      ),
                      if (!isDesktop)
                        _Button(
                          icon: Icons.volume_up_outlined,
                          label: strings.callSpeaker,
                          kind: calls.loud ? _Kind.on : _Kind.off,
                          toggled: calls.loud,
                          onPressed: () =>
                              unawaited(calls.setLoud(!calls.loud)),
                        ),
                      _Button(
                        icon: Icons.call_end,
                        label: strings.callHangUp,
                        kind: _Kind.end,
                        onPressed: calls.hangUp,
                      ),
                    ])
            Expanded(child: button),
        ],
      ),
    );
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
  final VoidCallback onPressed;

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
                fixedSize: const Size.square(68),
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
