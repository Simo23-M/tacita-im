#ifndef RUNNER_SCREEN_H_
#define RUNNER_SCREEN_H_

#include <flutter_linux/flutter_linux.h>
#include <gst/app/gstappsink.h>

#include "moving_texture.h"

// Where Flutter shows a video. Any thread can draw on it.
class Screen {
 public:
  explicit Screen(FlTextureRegistrar *textures);
  ~Screen();
  Screen(const Screen &) = delete;
  Screen &operator=(const Screen &) = delete;

  // Draws a picture made of red, green, blue and alpha, and frees it. It may be
  // null.
  void Draw(GstSample *sample);

  MovingTexture *texture() const { return texture_; }
  int64_t id() const { return fl_texture_get_id(FL_TEXTURE(texture_)); }

 private:
  FlTextureRegistrar *textures_;
  MovingTexture *texture_;
};

#endif  // RUNNER_SCREEN_H_
