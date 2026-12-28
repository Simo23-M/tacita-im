#ifndef RUNNER_CALLS_H_
#define RUNNER_CALLS_H_

#include <flutter_linux/flutter_linux.h>

#include <functional>
#include <memory>
#include <string>

#include "pipeline.h"

// What the system does for calls: the speaker, the microphone and the
// notification. Dart's side is lib/src/calls.dart, and Android's is Calls.kt.
//
// The sound itself comes from the Rust library, in app/rust/src/sound.rs.
class Calls {
 public:
  Calls(GApplication *application, FlBinaryMessenger *messenger,
        std::function<void()> show_window);
  ~Calls();
  Calls(const Calls &) = delete;
  Calls &operator=(const Calls &) = delete;

 private:
  static void OnCall(FlMethodChannel *channel, FlMethodCall *call,
                     gpointer self);
  static void OnAnswer(GSimpleAction *action, GVariant *unused, gpointer self);
  static void OnDecline(GSimpleAction *action, GVariant *unused, gpointer self);

  FlMethodResponse *Handle(const std::string &method, FlValue *arguments);
  void Notify(FlValue *arguments);
  void Withdraw();
  // Whether to keep the screen from turning off by itself.
  void StayOn(bool on);
  // Opens the speaker, which plays the ringtone too.
  void Play();
  // Opens the microphone, and tells whether it could.
  bool Record();
  void Tell(const char *method);

  GApplication *application_;
  std::function<void()> show_window_;
  FlMethodChannel *channel_;
  guint inhibition_ = 0;
  std::unique_ptr<Pipeline> speaker_;
  std::unique_ptr<Pipeline> microphone_;
};

#endif  // RUNNER_CALLS_H_
