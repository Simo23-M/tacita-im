import 'dart:async';

import 'package:camera/camera.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../model.dart';
import '../rust/api.dart';

/// Looks for an invite with the camera and returns its text. Pictures are read on
/// this device and never saved.
class ScanScreen extends StatefulWidget {
  const ScanScreen({super.key});

  @override
  State<ScanScreen> createState() => _ScanScreenState();
}

class _ScanScreenState extends State<ScanScreen> {
  late final AppLifecycleListener _lifecycle;
  CameraController? _camera;

  /// Grows whenever the camera must be given up, so that a start still under way
  /// knows that nobody wants it any more.
  int _session = 0;
  bool _reading = false;
  bool _done = false;
  bool _notAnInvite = false;
  Object? _problem;

  @override
  void initState() {
    super.initState();
    // Not onInactive: asking for permission also makes the app inactive.
    _lifecycle = AppLifecycleListener(
      onHide: () => setState(_stop),
      onShow: () => unawaited(_start()),
    );
    unawaited(_start());
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    _stop();
    super.dispose();
  }

  Future<void> _start() async {
    final session = ++_session;
    CameraController? camera;
    try {
      final cameras = await availableCameras();
      if (cameras.isEmpty) throw CameraException('NoCamera', null);
      final back = cameras.where(
        (camera) => camera.lensDirection == CameraLensDirection.back,
      );
      camera = CameraController(
        back.firstOrNull ?? cameras.first,
        ResolutionPreset.high,
        enableAudio: false,
        imageFormatGroup: ImageFormatGroup.yuv420,
      );
      await camera.initialize();
      if (session == _session) await camera.startImageStream(_onImage);
    } catch (error) {
      await _release(camera);
      if (session == _session && mounted) setState(() => _problem = error);
      return;
    }
    if (session != _session || !mounted) return _release(camera);
    setState(() {
      _camera = camera;
      _problem = null;
    });
  }

  void _stop() {
    _session++;
    final camera = _camera;
    _camera = null;
    unawaited(_release(camera));
  }

  Future<void> _release(CameraController? camera) async {
    if (camera == null) return;
    try {
      // Closing the camera would not stop these.
      if (camera.value.isStreamingImages) await camera.stopImageStream();
    } catch (_) {
      // Close it all the same.
    }
    try {
      await camera.dispose();
    } catch (_) {
      // It was already gone.
    }
  }

  /// Reads one picture at a time. The ones that arrive meanwhile are skipped.
  Future<void> _onImage(CameraImage image) async {
    if (_reading || _done || !mounted) return;
    _reading = true;
    try {
      final tacita = ModelScope.read(context).tacita;
      // The first plane holds the brightness, which is all a code needs.
      final luma = image.planes.first;
      final text = await tacita.scan(
        luma: luma.bytes,
        width: image.width,
        height: image.height,
        stride: luma.bytesPerRow,
      );
      if (text == null) return;
      final valid = await _isInvite(tacita, text);
      if (!mounted || _done) return;
      if (valid) {
        _done = true;
        Navigator.of(context).pop(text);
      } else {
        setState(() => _notAnInvite = true);
      }
    } catch (_) {
      // One unreadable picture: the next one comes at once.
    } finally {
      _reading = false;
    }
  }

  Future<bool> _isInvite(Tacita tacita, String text) async {
    try {
      await tacita.inviteHost(invite: text);
      return true;
    } on Problem {
      return false;
    }
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final camera = _camera;
    final message = switch (_problem) {
      CameraException(code: 'CameraAccessDenied') => strings.cameraDenied,
      null when _notAnInvite => strings.scanNotInvite,
      null => strings.scanHint,
      _ => strings.cameraFailed,
    };
    return Scaffold(
      appBar: AppBar(title: Text(strings.scan)),
      body: SafeArea(
        child: Column(
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(24, 8, 24, 16),
              child: Semantics(
                liveRegion: true,
                child: SizedBox(width: double.infinity, child: Text(message)),
              ),
            ),
            Expanded(
              child: _problem != null || camera == null
                  ? const SizedBox.shrink()
                  : Center(child: CameraPreview(camera)),
            ),
          ],
        ),
      ),
    );
  }
}
