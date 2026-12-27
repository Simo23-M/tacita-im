#ifndef RUNNER_PLAYER_H_
#define RUNNER_PLAYER_H_

#include <flutter_linux/flutter_linux.h>

#include <memory>
#include <string>

#include "moving_texture.h"
#include "pipeline.h"

// Plays voices and videos, from memory. Dart's side is lib/src/player.dart, and
// Android's is Player.kt.
class Player {
 public:
  Player(FlBinaryMessenger* messenger, FlTextureRegistrar* textures);
  ~Player();
  Player(const Player&) = delete;
  Player& operator=(const Player&) = delete;

 private:
  static void OnCall(FlMethodChannel* channel, FlMethodCall* call,
                     gpointer self);
  static void OnTrack(GstElement* demuxer, GstPad* pad, gpointer self);
  static gboolean OnTick(gpointer self);

  FlMethodResponse* Handle(const std::string& method, FlValue* arguments);
  // Reads `data` until it is ready to play, and tells whether it can.
  bool Open(FlValue* data);
  void Close();
  void OnMessage(GstMessage* message);
  int64_t Duration();
  void Tell(const char* what, FlValue* value);

  FlMethodChannel* channel_;
  FlTextureRegistrar* textures_;
  MovingTexture* texture_ = nullptr;
  std::unique_ptr<Pipeline> pipeline_;
  guint tick_ = 0;
};

#endif  // RUNNER_PLAYER_H_
