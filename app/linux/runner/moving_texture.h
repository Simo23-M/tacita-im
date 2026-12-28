#ifndef RUNNER_MOVING_TEXTURE_H_
#define RUNNER_MOVING_TEXTURE_H_

#include <flutter_linux/flutter_linux.h>

#include <cstdint>
#include <vector>

G_DECLARE_FINAL_TYPE(MovingTexture, moving_texture, TACITA, MOVING_TEXTURE,
                     FlPixelBufferTexture)

// A picture that changes, drawn by Flutter. Any thread can use it.
MovingTexture* moving_texture_new();

// Shows a new picture: red, green, blue and alpha of each pixel.
void moving_texture_show(MovingTexture* self, const uint8_t* pixels,
                         uint32_t width, uint32_t height);

// The latest picture, with its size. Empty if there is none.
std::vector<uint8_t> moving_texture_read(MovingTexture* self, uint32_t* width,
                                         uint32_t* height);

#endif  // RUNNER_MOVING_TEXTURE_H_
