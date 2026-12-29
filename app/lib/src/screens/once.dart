import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../file_view.dart';
import '../media_image.dart';
import '../model.dart';
import '../problem.dart';
import '../rust/api.dart';
import '../system.dart';
import '../theme.dart';

/// How long a photo that can be opened once stays on the screen. Zero is until it is closed.
String describeOnce(int seconds, Strings strings) =>
    seconds == 0 ? strings.onceUntilClosed : strings.onceSeconds(seconds);

/// A photo that can be opened once, in a chat. Nothing in it says what it shows.
class OnceView extends StatelessWidget {
  const OnceView(this.message, {super.key});

  final ChatMessage message;

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final muted = Palette.of(context).muted;
    final file = message.file;
    final seconds = file?.once ?? 0;
    final (title, detail) = switch (file) {
      null when message.outgoing => (strings.oncePhoto, null),
      null => (strings.onceOpened, null),
      _ when message.outgoing => (strings.oncePhoto, strings.fileSending),
      ChatFile(state: FileState.here) => (
        strings.onceOpen,
        describeOnce(seconds, strings),
      ),
      ChatFile(state: FileState.offered) => (
        strings.oncePhoto,
        fileSize(file.size, strings),
      ),
      ChatFile(state: FileState.gone) => (strings.oncePhoto, strings.fileGone),
      _ => (strings.oncePhoto, strings.fileFetching),
    };
    final onTap = switch (file) {
      null => null,
      ChatFile(state: FileState.here) when !message.outgoing => () => unawaited(
        Navigator.of(context)
            .push(MaterialPageRoute<void>(builder: (_) => OnceScreen(file))),
      ),
      ChatFile(state: FileState.offered || FileState.gone) => () => unawaited(
        fetchFile(context, file),
      ),
      _ => null,
    };
    final color = onTap == null ? muted : Theme.of(context).colorScheme.primary;
    return Semantics(
      button: onTap != null,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(2, 4, 8, 4),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            spacing: 10,
            children: [
              Icon(
                file == null ? Icons.hide_image_outlined : Icons.timer_outlined,
                color: color,
              ),
              Flexible(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(title, style: TextStyle(color: color, fontSize: 16)),
                    if (detail != null)
                      Text(
                        detail,
                        style: TextStyle(color: muted, fontSize: 13),
                      ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Opens it, and forgets it when its time is over or the screen is left. Elsewhere it no
/// longer exists.
class OnceScreen extends StatefulWidget {
  const OnceScreen(this.file, {super.key});

  final ChatFile file;

  @override
  State<OnceScreen> createState() => _OnceScreenState();
}

class _OnceScreenState extends State<OnceScreen> with WidgetsBindingObserver {
  System? _system;
  ui.Image? _image;
  Object? _problem;
  bool _begun = false;
  Timer? _clock;
  late int _left = widget.file.once ?? 0;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_begun) return;
    _begun = true;
    final model = ModelScope.read(context);
    final screen = View.of(context).physicalSize.longestSide;
    _system = model.system;
    unawaited(_open(model, screen.round().clamp(640, kIsWeb ? 2048 : 4096)));
  }

  Future<void> _open(AppModel model, int side) async {
    try {
      // Before there is anything to capture.
      await _system?.hideFromCapture(true);
      if (!mounted) return;
      final picture = await model.tacita.openOnce(
        message: widget.file.message,
        side: side,
      );
      // Not kept with the other pictures, which stay in memory for a while.
      final image = await draw(picture);
      if (!mounted) return image.dispose();
      setState(() => _image = image);
      if (_left > 0) _clock = Timer.periodic(const Duration(seconds: 1), _tick);
    } catch (error) {
      if (mounted) setState(() => _problem = error);
    } finally {
      await model.reload();
    }
  }

  void _tick(Timer clock) {
    if (_left > 1) return setState(() => _left--);
    _close();
  }

  void _close() {
    _clock?.cancel();
    if (!mounted) return;
    // Something else may be above it.
    if (ModalRoute.of(context) case final route? when route.isActive) {
      Navigator.of(context).removeRoute(route);
    }
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.hidden && _image != null) _close();
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _clock?.cancel();
    _image?.dispose();
    unawaited(_system?.hideFromCapture(false));
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    const white = TextStyle(color: Colors.white);
    return Scaffold(
      backgroundColor: Colors.black,
      appBar: AppBar(
        backgroundColor: Colors.black,
        foregroundColor: Colors.white,
        actions: [
          if (_clock != null)
            Center(
              child: Text(
                strings.onceSeconds(_left),
                style: white.copyWith(fontSize: 17),
              ),
            ),
          const SizedBox(width: 24),
        ],
      ),
      body: Center(
        child: switch ((_image, _problem)) {
          (final image?, _) => Semantics(
            label: strings.photo,
            image: true,
            child: SizedBox.expand(
              child: InteractiveViewer(
                maxScale: 6,
                child: RawImage(image: image, fit: BoxFit.contain),
              ),
            ),
          ),
          (_, final problem?) => Padding(
            padding: const EdgeInsets.all(24),
            child: Text(explain(problem, strings), style: white),
          ),
          _ => const CircularProgressIndicator(color: Colors.white),
        },
      ),
    );
  }
}
