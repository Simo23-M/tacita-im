#include "player.h"

#include <gst/app/gstappsink.h>

#include <cstring>
#include <vector>

namespace {

constexpr char kChannel[] = "im.tacita.app/player";
// How often the position is told, in milliseconds.
constexpr guint kInterval = 100;

// The formats that Tacita sends, and how to play them. Everything is named one
// by one: GStreamer must not look for a decoder that suits what someone sent.
struct Track {
  const char* type;
  const char* description;
};
constexpr Track kTracks[] = {
    {"audio/x-opus",
     "queue ! opusdec ! audioconvert ! audioresample ! autoaudiosink"},
    {"audio/mpeg",
     "queue ! avdec_aac ! audioconvert ! audioresample ! autoaudiosink"},
    {"video/x-h264",
     "queue ! avdec_h264 ! video/x-raw,width=[1,4096],height=[1,4096] ! "
     "videoflip method=automatic ! videoconvert ! video/x-raw,format=RGBA ! "
     "appsink name=video max-buffers=2"},
};

struct Screen {
  FlTextureRegistrar* textures;
  MovingTexture* texture;
};

void Draw(Screen* screen, GstSample* sample) {
  if (sample == nullptr) return;
  const GstStructure* shape =
      gst_caps_get_structure(gst_sample_get_caps(sample), 0);
  int width = 0, height = 0;
  gst_structure_get_int(shape, "width", &width);
  gst_structure_get_int(shape, "height", &height);
  GstBuffer* buffer = gst_sample_get_buffer(sample);
  GstMapInfo map;
  if (gst_buffer_map(buffer, &map, GST_MAP_READ)) {
    if (map.size == size_t{4} * width * height) {
      moving_texture_show(screen->texture, map.data, width, height);
      fl_texture_registrar_mark_texture_frame_available(
          screen->textures, FL_TEXTURE(screen->texture));
    }
    gst_buffer_unmap(buffer, &map);
  }
  gst_sample_unref(sample);
}

GstFlowReturn OnFirstPicture(GstAppSink* sink, gpointer screen) {
  Draw(static_cast<Screen*>(screen), gst_app_sink_pull_preroll(sink));
  return GST_FLOW_OK;
}

GstFlowReturn OnPicture(GstAppSink* sink, gpointer screen) {
  Draw(static_cast<Screen*>(screen), gst_app_sink_pull_sample(sink));
  return GST_FLOW_OK;
}

}  // namespace

Player::Player(FlBinaryMessenger* messenger, FlTextureRegistrar* textures)
    : textures_(textures) {
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  channel_ = fl_method_channel_new(messenger, kChannel, FL_METHOD_CODEC(codec));
  fl_method_channel_set_method_call_handler(channel_, OnCall, this, nullptr);
}

Player::~Player() {
  Close();
  fl_method_channel_set_method_call_handler(channel_, nullptr, nullptr,
                                            nullptr);
  g_object_unref(channel_);
}

void Player::OnCall(FlMethodChannel* channel, FlMethodCall* call,
                    gpointer self) {
  g_autoptr(FlMethodResponse) response = static_cast<Player*>(self)->Handle(
      fl_method_call_get_name(call), fl_method_call_get_args(call));
  g_autoptr(GError) error = nullptr;
  if (!fl_method_call_respond(call, response, &error)) {
    g_warning("cannot answer: %s", error->message);
  }
}

FlMethodResponse* Player::Handle(const std::string& method,
                                 FlValue* arguments) {
  g_autoptr(FlValue) result = nullptr;
  if (method == "play" || method == "probe") {
    if (!Open(arguments)) {
      return FL_METHOD_RESPONSE(
          fl_method_error_response_new("unreadable", nullptr, nullptr));
    }
    uint32_t width = 0, height = 0;
    std::vector<uint8_t> pixels =
        moving_texture_read(texture_, &width, &height);
    result = fl_value_new_map();
    fl_value_set_string_take(result, "duration", fl_value_new_int(Duration()));
    if (method == "probe") {
      fl_value_set_string_take(result, "width", fl_value_new_int(width));
      fl_value_set_string_take(result, "height", fl_value_new_int(height));
      fl_value_set_string_take(
          result, "pixels",
          fl_value_new_uint8_list(pixels.data(), pixels.size()));
      Close();
    } else {
      // A voice has nothing to show.
      if (!pixels.empty()) {
        const int64_t id = fl_texture_get_id(FL_TEXTURE(texture_));
        fl_value_set_string_take(result, "texture", fl_value_new_int(id));
      }
      gst_element_set_state(pipeline_->element(), GST_STATE_PLAYING);
      tick_ = g_timeout_add(kInterval, OnTick, this);
    }
  } else if (method == "pause" || method == "resume") {
    if (pipeline_ != nullptr) {
      gst_element_set_state(pipeline_->element(), method == "pause"
                                                      ? GST_STATE_PAUSED
                                                      : GST_STATE_PLAYING);
    }
  } else if (method == "seek") {
    if (pipeline_ != nullptr) {
      gst_element_seek_simple(pipeline_->element(), GST_FORMAT_TIME,
                              static_cast<GstSeekFlags>(GST_SEEK_FLAG_FLUSH |
                                                        GST_SEEK_FLAG_ACCURATE),
                              fl_value_get_int(arguments) * GST_MSECOND);
    }
  } else if (method == "stop") {
    Close();
  } else {
    return FL_METHOD_RESPONSE(fl_method_not_implemented_response_new());
  }
  return FL_METHOD_RESPONSE(fl_method_success_response_new(result));
}

bool Player::Open(FlValue* data) {
  Close();
  const uint8_t* bytes = fl_value_get_uint8_list(data);
  const size_t length = fl_value_get_length(data);
  if (length < 4) return false;
  const bool ogg = std::memcmp(bytes, "OggS", 4) == 0;
  const std::string description = std::string("giostreamsrc name=source ! ") +
                                  (ogg ? "oggdemux" : "qtdemux") +
                                  " name=tracks";
  g_autoptr(GError) error = nullptr;
  pipeline_ =
      std::make_unique<Pipeline>(gst_parse_launch(description.c_str(), &error));
  if (error != nullptr) {
    g_warning("cannot play: %s", error->message);
    Close();
    return false;
  }
  texture_ = moving_texture_new();
  fl_texture_registrar_register_texture(textures_, FL_TEXTURE(texture_));

  GstBin* bin = GST_BIN(pipeline_->element());
  g_autoptr(GBytes) copy = g_bytes_new(bytes, length);
  g_autoptr(GInputStream) stream = g_memory_input_stream_new_from_bytes(copy);
  g_autoptr(GstElement) source = gst_bin_get_by_name(bin, "source");
  g_object_set(source, "stream", stream, nullptr);
  g_autoptr(GstElement) tracks = gst_bin_get_by_name(bin, "tracks");
  g_signal_connect(tracks, "pad-added", G_CALLBACK(OnTrack), this);
  g_signal_connect_swapped(tracks, "no-more-pads",
                           G_CALLBACK(+[](Pipeline* it) { it->Announce(); }),
                           pipeline_.get());
  // Once with the tracks still to be found, and once with all of them.
  if (!pipeline_->Reach(GST_STATE_PAUSED) ||
      !pipeline_->WaitForAnnouncement() ||
      !pipeline_->Reach(GST_STATE_PAUSED)) {
    Close();
    return false;
  }
  pipeline_->Watch([this](GstMessage* message) { OnMessage(message); });
  return true;
}

void Player::Close() {
  g_clear_handle_id(&tick_, g_source_remove);
  // First, because until then it draws on the texture.
  pipeline_.reset();
  if (texture_ != nullptr) {
    fl_texture_registrar_unregister_texture(textures_, FL_TEXTURE(texture_));
    g_clear_object(&texture_);
  }
}

// Runs in a thread of GStreamer, while `Open` waits.
void Player::OnTrack(GstElement* demuxer, GstPad* pad, gpointer pointer) {
  Player* self = static_cast<Player*>(pointer);
  g_autoptr(GstCaps) caps = gst_pad_get_current_caps(pad);
  if (caps == nullptr) return;
  const GstStructure* type = gst_caps_get_structure(caps, 0);
  for (const Track& track : kTracks) {
    if (!gst_structure_has_name(type, track.type)) continue;
    g_autoptr(GError) error = nullptr;
    GstElement* branch =
        gst_parse_bin_from_description(track.description, TRUE, &error);
    if (error != nullptr) {
      GST_ELEMENT_ERROR(demuxer, CORE, MISSING_PLUGIN, ("%s", error->message),
                        (nullptr));
      if (branch != nullptr) gst_object_unref(branch);
      return;
    }
    g_autoptr(GstElement) sink = gst_bin_get_by_name(GST_BIN(branch), "video");
    if (sink != nullptr) {
      GstAppSinkCallbacks callbacks = {};
      callbacks.new_preroll = OnFirstPicture;
      callbacks.new_sample = OnPicture;
      gst_app_sink_set_callbacks(
          GST_APP_SINK(sink), &callbacks,
          new Screen{self->textures_, self->texture_},
          [](gpointer screen) { delete static_cast<Screen*>(screen); });
    }
    gst_bin_add(GST_BIN(self->pipeline_->element()), branch);
    gst_element_sync_state_with_parent(branch);
    g_autoptr(GstPad) input = gst_element_get_static_pad(branch, "sink");
    gst_pad_link(pad, input);
    return;
  }
}

void Player::OnMessage(GstMessage* message) {
  if (GST_MESSAGE_TYPE(message) != GST_MESSAGE_EOS &&
      GST_MESSAGE_TYPE(message) != GST_MESSAGE_ERROR) {
    return;
  }
  // Dart answers by closing it.
  g_clear_handle_id(&tick_, g_source_remove);
  Tell("ended", fl_value_new_null());
}

int64_t Player::Duration() {
  gint64 duration = 0;
  gst_element_query_duration(pipeline_->element(), GST_FORMAT_TIME, &duration);
  return duration / GST_MSECOND;
}

gboolean Player::OnTick(gpointer pointer) {
  Player* self = static_cast<Player*>(pointer);
  GstElement* element = self->pipeline_->element();
  gint64 position = 0;
  if (GST_STATE(element) == GST_STATE_PLAYING &&
      gst_element_query_position(element, GST_FORMAT_TIME, &position)) {
    self->Tell("position", fl_value_new_int(position / GST_MSECOND));
  }
  return G_SOURCE_CONTINUE;
}

void Player::Tell(const char* what, FlValue* value) {
  g_autoptr(FlValue) owned = value;
  fl_method_channel_invoke_method(channel_, what, owned, nullptr, nullptr,
                                  nullptr);
}
