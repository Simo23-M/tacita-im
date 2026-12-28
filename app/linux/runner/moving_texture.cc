#include "moving_texture.h"

#include <mutex>
#include <new>

struct _MovingTexture {
  FlPixelBufferTexture parent_instance;
  std::mutex mutex;
  std::vector<uint8_t> latest;
  // What Flutter is reading. It must not change until the next time it asks.
  std::vector<uint8_t> drawn;
  uint32_t width;
  uint32_t height;
};

G_DEFINE_TYPE(MovingTexture, moving_texture, fl_pixel_buffer_texture_get_type())

static gboolean moving_texture_copy_pixels(FlPixelBufferTexture* texture,
                                           const uint8_t** pixels,
                                           uint32_t* width, uint32_t* height,
                                           GError** error) {
  MovingTexture* self = TACITA_MOVING_TEXTURE(texture);
  std::lock_guard<std::mutex> lock(self->mutex);
  self->drawn = self->latest;
  *pixels = self->drawn.data();
  *width = self->width;
  *height = self->height;
  return TRUE;
}

static void moving_texture_finalize(GObject* object) {
  MovingTexture* self = TACITA_MOVING_TEXTURE(object);
  self->mutex.~mutex();
  self->latest.~vector();
  self->drawn.~vector();
  G_OBJECT_CLASS(moving_texture_parent_class)->finalize(object);
}

static void moving_texture_class_init(MovingTextureClass* klass) {
  G_OBJECT_CLASS(klass)->finalize = moving_texture_finalize;
  FL_PIXEL_BUFFER_TEXTURE_CLASS(klass)->copy_pixels =
      moving_texture_copy_pixels;
}

// GObject gives memory full of zeros, where nothing has been built yet.
static void moving_texture_init(MovingTexture* self) {
  new (&self->mutex) std::mutex();
  new (&self->latest) std::vector<uint8_t>();
  new (&self->drawn) std::vector<uint8_t>();
}

MovingTexture* moving_texture_new() {
  return TACITA_MOVING_TEXTURE(
      g_object_new(moving_texture_get_type(), nullptr));
}

void moving_texture_show(MovingTexture* self, const uint8_t* pixels,
                         uint32_t width, uint32_t height) {
  std::lock_guard<std::mutex> lock(self->mutex);
  self->latest.assign(pixels, pixels + size_t{width} * height * 4);
  self->width = width;
  self->height = height;
}

std::vector<uint8_t> moving_texture_read(MovingTexture* self, uint32_t* width,
                                         uint32_t* height) {
  std::lock_guard<std::mutex> lock(self->mutex);
  *width = self->width;
  *height = self->height;
  return self->latest;
}
