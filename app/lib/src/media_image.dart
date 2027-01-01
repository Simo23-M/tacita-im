import 'dart:async';
import 'dart:math';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
// Flutter's own `Animation` is another thing.
import 'package:flutter/widgets.dart' hide Animation;

import 'rust/api.dart';

/// A picture read by Rust, never by the system's decoders: it may come from anyone.
///
/// Flutter keeps the latest ones in memory and stops those that move while they are not on
/// the screen, as it does with any other.
@immutable
class MediaImage extends ImageProvider<MediaImage> {
  const MediaImage._(this._key, this._still, this._moving);

  /// The file of a message, once it is here.
  MediaImage.file(Tacita tacita, int message, {required int side})
    : this._(
        (tacita, 'file', message, side),
        (() => tacita.picture(message: message, side: side)),
        (() => tacita.animation(message: message, side: side)),
      );

  /// What to show until then.
  MediaImage.preview(Tacita tacita, ChatFile file)
    : this._(
        (tacita, 'preview', file.message, _previewSide),
        (() => tacita.preview(data: file.preview, side: _previewSide)),
        null,
      );

  MediaImage.sticker(Tacita tacita, int id, {required int side})
    : this._(
        (tacita, 'sticker', id, side),
        (() async => tacita.preview(
          data: await tacita.sticker(id: id),
          side: side,
        )),
        (() async => tacita.previewAnimation(
          data: await tacita.sticker(id: id),
          side: side,
        )),
      );

  /// What is about to be sent.
  MediaImage.draft(Tacita tacita, Draft draft, {required int side})
    : this._(
        (tacita, 'draft', identityHashCode(draft), side),
        (() => tacita.preview(data: draft.data, side: side)),
        (() => tacita.previewAnimation(data: draft.data, side: side)),
      );

  /// The first moment of a video that is about to be sent.
  MediaImage.moment(Tacita tacita, Draft draft)
    : this._(
        (tacita, 'moment', identityHashCode(draft), _previewSide),
        (() => tacita.preview(data: draft.preview, side: _previewSide)),
        null,
      );

  /// The other person in a chat.
  MediaImage.face(Tacita tacita, ChatSummary chat, {required int side})
    : this._(
        (tacita, 'face', chat.id, chat.picture),
        (() async =>
            await tacita.chatPicture(chat: chat.id, side: side) ??
            (throw Problem.noFile)),
        null,
      );

  /// What is behind the messages of a chat. [photo] says which one it is.
  MediaImage.wallpaper(Tacita tacita, String chat, String photo)
    : this._(
        (tacita, 'wallpaper', chat, photo),
        (() async =>
            await tacita.wallpaperPhoto(chat: chat, side: _wallpaperSide) ??
            (throw Problem.noFile)),
        null,
      );

  /// A picture that is already in memory.
  MediaImage.data(Tacita tacita, Uint8List data, {required int side})
    : this._(
        (tacita, 'data', data, side),
        (() => tacita.preview(data: data, side: side)),
        null,
      );

  static const _previewSide = 160;

  /// As long as it is saved.
  static const _wallpaperSide = 1920;

  /// Two with the same key are the same picture.
  final Object _key;
  final Future<Picture> Function() _still;
  final Future<Animation?> Function()? _moving;

  @override
  Future<MediaImage> obtainKey(ImageConfiguration configuration) =>
      SynchronousFuture(this);

  @override
  ImageStreamCompleter loadImage(MediaImage key, ImageDecoderCallback decode) =>
      MultiFrameImageStreamCompleter(codec: _open(), scale: 1);

  Future<ui.Codec> _open() async {
    final animation = await _moving?.call();
    return animation == null ? _Still(await _still()) : _Moving(animation);
  }

  @override
  bool operator ==(Object other) => other is MediaImage && other._key == _key;

  @override
  int get hashCode => _key.hashCode;
}

class _Still implements ui.Codec {
  _Still(this._picture);

  final Picture _picture;

  @override
  int get frameCount => 1;

  @override
  int get repetitionCount => 0;

  @override
  Future<ui.FrameInfo> getNextFrame() => _draw(_picture, Duration.zero);

  @override
  void dispose() {}
}

class _Moving implements ui.Codec {
  _Moving(this._animation);

  final Animation _animation;

  /// Not known before reading them all: what matters is that they are more than one.
  @override
  int get frameCount => 2;

  /// Without end.
  @override
  int get repetitionCount => -1;

  @override
  Future<ui.FrameInfo> getNextFrame() async {
    final frame = await _animation.advance();
    return _draw(frame.picture, Duration(milliseconds: frame.duration));
  }

  @override
  void dispose() => _animation.dispose();
}

class _Frame implements ui.FrameInfo {
  _Frame(this.image, this.duration);

  @override
  final ui.Image image;

  @override
  final Duration duration;
}

Future<ui.FrameInfo> _draw(Picture picture, Duration duration) async =>
    _Frame(await draw(picture), duration);

/// Whoever asks for it must dispose of it.
Future<ui.Image> draw(Picture picture) {
  final done = Completer<ui.Image>();
  ui.decodeImageFromPixels(
    picture.pixels,
    picture.width,
    picture.height,
    ui.PixelFormat.rgba8888,
    done.complete,
  );
  return done.future;
}

/// Makes a picture that this person has chosen ready to be sent. If Rust does not know
/// its format, as with the photos of some phones, asks the system.
Future<Draft> prepare(
  Tacita tacita,
  Uint8List data, {
  PictureUse purpose = PictureUse.photo,
}) async {
  try {
    return await tacita.prepare(data: data, purpose: purpose);
  } on Problem catch (problem) {
    if (problem != Problem.badPicture) rethrow;
    final (width, height, pixels) = await _decode(data) ?? (throw problem);
    return tacita.preparePixels(
      width: width,
      height: height,
      pixels: pixels,
      purpose: purpose,
    );
  }
}

/// As many pixels as a photo can have when it is sent, so that Rust decides how many to keep.
Future<(int, int, Uint8List)?> _decode(Uint8List data) async {
  // In a page they have to reach the device, one by one.
  const most = kIsWeb ? 2048 * 2048 : 16000000;
  try {
    final codec = await ui.instantiateImageCodecWithSize(
      await ui.ImmutableBuffer.fromUint8List(data),
      getTargetSize: (width, height) {
        final scale = min(1.0, sqrt(most / (width * height)));
        return ui.TargetImageSize(
          width: max(1, (width * scale).floor()),
          height: max(1, (height * scale).floor()),
        );
      },
    );
    final image = (await codec.getNextFrame()).image;
    codec.dispose();
    final pixels = await image.toByteData(
      format: ui.ImageByteFormat.rawStraightRgba,
    );
    final size = (image.width, image.height);
    image.dispose();
    if (pixels == null) return null;
    return (size.$1, size.$2, pixels.buffer.asUint8List());
  } catch (_) {
    // Whatever the engine complains about, this is not a picture for us.
    return null;
  }
}
