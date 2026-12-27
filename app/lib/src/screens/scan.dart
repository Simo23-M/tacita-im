import 'dart:async';

import 'package:camera/camera.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/strings.dart';
import '../model.dart';
import '../rust/api.dart';

/// Looks for a QR code with the camera and returns what [read] makes of it. Pictures are
/// read on this device and never saved.
class ScanScreen<T extends Object> extends StatefulWidget {
  const ScanScreen({
    required this.hint,
    required this.wrong,
    required this.read,
    super.key,
  });

  /// What to point the camera at.
  final String hint;

  /// Shown after a code that is something else.
  final String wrong;

  /// Null if the text is something else.
  final Future<T?> Function(Tacita tacita, String text) read;

  @override
  State<ScanScreen<T>> createState() => _ScanScreenState<T>();
}

class _ScanScreenState<T extends Object> extends State<ScanScreen<T>> {
  late final AppLifecycleListener _lifecycle;
  CameraController? _camera;

  /// Grows whenever the camera must be given up, so that a start still under way
  /// knows that nobody wants it any more.
  int _session = 0;
  bool _reading = false;
  bool _done = false;
  bool _wrong = false;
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
      final result = await widget.read(tacita, text);
      if (!mounted || _done) return;
      if (result != null) {
        _done = true;
        Navigator.of(context).pop(result);
      } else {
        setState(() => _wrong = true);
      }
    } catch (_) {
      // One unreadable picture: the next one comes at once.
    } finally {
      _reading = false;
    }
  }

  @override
  Widget build(BuildContext context) {
    final strings = Strings.of(context);
    final camera = _camera;
    final message = switch (_problem) {
      CameraException(code: 'CameraAccessDenied') => strings.cameraDenied,
      null when _wrong => widget.wrong,
      null => widget.hint,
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
