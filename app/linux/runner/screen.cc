#include "screen.h"

Screen::Screen(FlTextureRegistrar *textures)
    : textures_(textures), texture_(moving_texture_new()) {
  fl_texture_registrar_register_texture(textures_, FL_TEXTURE(texture_));
}

Screen::~Screen() {
  fl_texture_registrar_unregister_texture(textures_, FL_TEXTURE(texture_));
  g_object_unref(texture_);
}

void Screen::Draw(GstSample *sample) {
  if (sample == nullptr) return;
  const GstStructure *shape =
      gst_caps_get_structure(gst_sample_get_caps(sample), 0);
  int width = 0, height = 0;
  gst_structure_get_int(shape, "width", &width);
  gst_structure_get_int(shape, "height", &height);
  GstBuffer *buffer = gst_sample_get_buffer(sample);
  GstMapInfo map;
  if (gst_buffer_map(buffer, &map, GST_MAP_READ)) {
    if (map.size == size_t{4} * width * height) {
      moving_texture_show(texture_, map.data, width, height);
      fl_texture_registrar_mark_texture_frame_available(textures_,
                                                        FL_TEXTURE(texture_));
    }
    gst_buffer_unmap(buffer, &map);
  }
  gst_sample_unref(sample);
}
