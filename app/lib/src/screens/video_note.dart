import 'dart:async';
import 'dart:io';

import 'package:camera/camera.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../playback.dart';
import '../player.dart';
import '../problem.dart';

/// Records a short video of who is holding the phone, and closes with it.
class VideoNoteScreen extends StatefulWidget {
  const VideoNoteScreen({super.key});

  @override
  State<VideoNoteScreen> createState() => _VideoNoteScreenState();
}

class _VideoNoteScreenState extends State<VideoNoteScreen> {
  static const _longest = Duration(minutes: 1);

  late final AppLifecycleListener _lifecycle;
  CameraController? _camera;
  Object? _problem;
  Timer? _clock;
  Duration _recorded = Duration.zero;

  /// Starting or ending.
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    // Whoever comes back does not expect to be on camera.
    _lifecycle = AppLifecycleListener(
      onHide: () {
        if (mounted) Navigator.pop(context);
      },
    );
    unawaited(_open());
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    _clock?.cancel();
    unawaited(_discard(_camera));
    super.dispose();
  }

  Future<void> _open() async {
    CameraController? camera;
    try {
      final cameras = await availableCameras();
      if (cameras.isEmpty) throw MediaProblem.noCamera;
      final front = cameras.where(
        (camera) => camera.lensDirection == CameraLensDirection.front,
      );
      camera = CameraController(
        front.firstOrNull ?? cameras.first,
        ResolutionPreset.medium,
        videoBitrate: 900000,
        audioBitrate: 48000,
      );
      await camera.initialize();
      if (!mounted) return await _discard(camera);
      setState(() => _camera = camera);
    } catch (_) {
      await _discard(camera);
      if (mounted) setState(() => _problem = MediaProblem.noCamera);
    }
  }

  static Future<void> _discard(CameraController? camera) async {
    if (camera == null) return;
    try {
      if (camera.value.isRecordingVideo) await _read(camera);
    } catch (_) {
      // Close it all the same.
    }
    try {
      await camera.dispose();
    } catch (_) {
      // It was already gone.
    }
  }

  /// The camera only writes to a file, which is not encrypted: it must not stay.
  static Future<Uint8List> _read(CameraController camera) async {
    final file = File((await camera.stopVideoRecording()).path);
    try {
      return await file.readAsBytes();
    } finally {
      await file.delete();
    }
  }

  Future<void> _press(CameraController camera) async {
    if (_busy) return;
    setState(() => _busy = true);
    try {
      if (!camera.value.isRecordingVideo) {
        await camera.startVideoRecording();
        _clock = Timer.periodic(const Duration(seconds: 1), (_) {
          setState(() => _recorded += const Duration(seconds: 1));
          if (_recorded >= _longest) unawaited(_press(camera));
        });
      } else {
        _clock?.cancel();
        final data = await _read(camera);
        if (mounted) Navigator.pop(context, data);
        return;
      }
    } catch (_) {
      _problem = MediaProblem.noCamera;
    }
    if (mounted) setState(() => _busy = false);
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final camera = _camera;
    final recording = camera?.value.isRecordingVideo ?? false;
    return Scaffold(
      appBar: AppBar(title: Text(strings.videoNote)),
      body: SafeArea(
        child: Column(
          children: [
            Expanded(
              child: switch ((_problem, camera)) {
                (final problem?, _) => Padding(
                  padding: const EdgeInsets.all(24),
                  child: Text(explain(problem, strings)),
                ),
                (_, null) => const SizedBox.shrink(),
                (_, final camera?) => Padding(
                  padding: const EdgeInsets.all(24),
                  child: Center(
                    child: AspectRatio(
                      aspectRatio: 1,
                      child: ClipOval(
                        child: FittedBox(
                          fit: BoxFit.cover,
                          child: SizedBox(
                            width: 300,
                            child: CameraPreview(camera),
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              },
            ),
            Text(
              recording ? describeDuration(_recorded) : strings.videoNoteHint,
            ),
            Padding(
              padding: const EdgeInsets.all(24),
              child: IconButton.filled(
                tooltip: recording ? strings.stop : strings.record,
                iconSize: 36,
                padding: const EdgeInsets.all(16),
                icon: Icon(recording ? Icons.stop : Icons.videocam),
                onPressed: camera == null || _problem != null || _busy
                    ? null
                    : () => unawaited(_press(camera)),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
