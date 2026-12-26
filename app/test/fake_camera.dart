import 'dart:async';
import 'dart:typed_data';

import 'package:camera_platform_interface/camera_platform_interface.dart';
import 'package:flutter/widgets.dart';
import 'package:plugin_platform_interface/plugin_platform_interface.dart';

/// A camera that shows what the test tells it to.
class FakeCamera extends CameraPlatform with MockPlatformInterfaceMixin {
  final cameras = [
    const CameraDescription(
      name: 'back',
      lensDirection: CameraLensDirection.back,
      sensorOrientation: 90,
    ),
  ];

  /// How many are in use.
  int open = 0;
  bool? audio;
  String? error;

  /// If set, starting waits for it.
  Completer<void>? starting;
  StreamController<CameraImageData>? _images;
  final _errors = StreamController<CameraErrorEvent>.broadcast();

  bool get streaming => _images != null;

  void show(String text) {
    final bytes = Uint8List.fromList(text.codeUnits);
    _images!.add(
      CameraImageData(
        format: const CameraImageFormat(ImageFormatGroup.yuv420, raw: 35),
        width: 1,
        height: 1,
        planes: [CameraImagePlane(bytes: bytes, bytesPerRow: 1)],
      ),
    );
  }

  @override
  Future<List<CameraDescription>> availableCameras() async => cameras;

  @override
  Future<int> createCameraWithSettings(
    CameraDescription cameraDescription,
    MediaSettings? mediaSettings,
  ) async {
    await starting?.future;
    if (error case final error?) throw CameraException(error, null);
    audio = mediaSettings?.enableAudio;
    return ++open;
  }

  @override
  Stream<CameraInitializedEvent> onCameraInitialized(int cameraId) =>
      Stream.value(
        CameraInitializedEvent(
          cameraId,
          1280,
          720,
          ExposureMode.auto,
          true,
          FocusMode.auto,
          true,
        ),
      );

  @override
  Future<void> initializeCamera(
    int cameraId, {
    ImageFormatGroup imageFormatGroup = ImageFormatGroup.unknown,
  }) async {}

  @override
  Stream<CameraErrorEvent> onCameraError(int cameraId) => _errors.stream;

  @override
  Stream<DeviceOrientationChangedEvent> onDeviceOrientationChanged() =>
      const Stream.empty();

  @override
  bool supportsImageStreaming() => true;

  @override
  Stream<CameraImageData> onStreamedFrameAvailable(
    int cameraId, {
    CameraImageStreamOptions? options,
  }) {
    // Its own cancellation: the one of broadcast streams never ends in tests.
    final images = StreamController<CameraImageData>(
      onCancel: () async => _images = null,
    );
    _images = images;
    return images.stream;
  }

  @override
  Widget buildPreview(int cameraId) => const SizedBox.expand();

  @override
  Future<void> dispose(int cameraId) async => open--;
}
