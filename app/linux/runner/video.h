#ifndef RUNNER_VIDEO_H_
#define RUNNER_VIDEO_H_

#include <flutter_linux/flutter_linux.h>

#include <atomic>
#include <map>
#include <memory>
#include <string>
#include <thread>

#include "pipeline.h"
#include "screen.h"

// The camera of this computer, and what the cameras of the others see.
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
    // The lane of the pictures, or zero for the camera of this computer.
    int32_t lane = 0;
    std::unique_ptr<Screen> screen;
    std::unique_ptr<Pipeline> pipeline;
    // The size that Dart knows, one number for both sides. Zero to tell it
    // again.
    std::atomic<int64_t> told{0};
  };

  // Draws what arrives in a lane, until it is deleted.
  struct Other {
    View view;
    std::atomic<bool> looking{true};
    std::thread decoding;

    ~Other();
    // Gives what arrives to the decoder, in a thread of its own.
    void Decode();
  };

  static void OnCall(FlMethodChannel *channel, FlMethodCall *call,
                     gpointer self);
  static GstFlowReturn OnPicture(GstAppSink *sink, gpointer view);

  FlMethodResponse *Handle(const std::string &method, FlValue *arguments);
  // Opens the camera, and tells whether it could.
  bool Film();
  // Starts to draw what arrives in a lane. Returns the texture, or zero if it
  // cannot.
  int64_t Look(int32_t lane);
  // Makes a view out of a pipeline that ends with an appsink called `screen`.
  bool Launch(View *view, const std::string &description);
  void OnMessage(View *view, GstMessage *message);
  void Tell(const char *what, FlValue *value);

  FlMethodChannel *channel_;
  FlTextureRegistrar *textures_;
  View camera_;
  std::map<int32_t, std::unique_ptr<Other>> others_;
};

#endif  // RUNNER_VIDEO_H_
