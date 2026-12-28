#ifndef RUNNER_CONVERTER_H_
#define RUNNER_CONVERTER_H_

#include <gio/gio.h>

#include <functional>

// Receives the new video, or null if it could not be made.
using OnConverted = std::function<void(GBytes *)>;

// Makes an MP4 with H.264 and AAC, which every device can play, of any video
// that GStreamer can read. What is already so stays as it is, and the rest is
// made as small as Shrinker.kt does on Android. It happens in memory: a file
// would stay on the disk without encryption.
//
// Only for what the person chooses: here GStreamer looks for any decoder that
// suits it, while player.cc names the few for what arrives.
void ConvertVideo(GFile *source, OnConverted done);

#endif  // RUNNER_CONVERTER_H_
