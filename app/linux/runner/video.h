#ifndef RUNNER_VIDEO_H_
#define RUNNER_VIDEO_H_

#include <flutter_linux/flutter_linux.h>

#include <atomic>
#include <memory>
#include <string>
#include <thread>

#include "pipeline.h"
#include "screen.h"

// The camera of this computer, and what the camera of the other person sees.
// Dart's side is lib/src/video.dart, and Android's is Video.kt.
//
// Pictures go to the Rust library and come from it, in app/rust/src/picture.rs.
class Video {
 public:
  Video(FlBinaryMessenger *messenger, FlTextureRegistrar *textures);
  ~Video();
  Video(const Video &) = delete;
  Video &operator=(const Video &) = delete;

 private:
  // A screen with the pipeline that draws on it.
  struct View {
    // Told with the size of the pictures, when it changes.
    const char *event;
    std::unique_ptr<Screen> screen;
    std::unique_ptr<Pipeline> pipeline;
    // The size that Dart knows, one number for both sides. Zero to tell it
    // again.
    std::atomic<int64_t> told{0};
  };

  static void OnCall(FlMethodChannel *channel, FlMethodCall *call,
                     gpointer self);
  static GstFlowReturn OnPicture(GstAppSink *sink, gpointer view);

  FlMethodResponse *Handle(const std::string &method, FlValue *arguments);
  // Opens the camera, and tells whether it could.
  bool Film();
  // Starts to draw what arrives, and tells whether it could.
  bool Look();
  void LookAway();
  // Makes a view out of a pipeline that ends with an appsink called `screen`.
  bool Launch(View *view, const std::string &description);
  void OnMessage(View *view, GstMessage *message);
  // Gives what arrives to the decoder, in a thread of its own.
  void Decode();
  void Tell(const char *what, FlValue *value);

  FlMethodChannel *channel_;
  FlTextureRegistrar *textures_;
  View camera_{"filmed"};
  View other_{"seen"};
  std::atomic<bool> looking_{false};
  std::thread decoding_;
};

#endif  // RUNNER_VIDEO_H_
