#ifndef RUNNER_RECORDER_H_
#define RUNNER_RECORDER_H_

#include <flutter_linux/flutter_linux.h>

#include <memory>

#include "pipeline.h"

// Records voices, in memory. Dart's side is lib/src/recorder.dart, and
// Android's is Recorder.kt.
class Recorder {
 public:
  explicit Recorder(FlBinaryMessenger* messenger);
  ~Recorder();
  Recorder(const Recorder&) = delete;
  Recorder& operator=(const Recorder&) = delete;

 private:
  static void OnCall(FlMethodChannel* channel, FlMethodCall* call,
                     gpointer self);

  // Tells whether there is a microphone.
  bool Start();
  // Null if nothing was being recorded.
  FlValue* Finish();
  void OnMessage(GstMessage* message);

  FlMethodChannel* channel_;
  std::unique_ptr<Pipeline> pipeline_;
};

#endif  // RUNNER_RECORDER_H_
