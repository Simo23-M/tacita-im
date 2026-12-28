#include "video.h"

#include <dlfcn.h>
#include <gst/app/gstappsrc.h>
#include <gst/video/video.h>

#include <cstdint>
#include <cstdlib>
#include <vector>

namespace {

constexpr char kChannel[] = "im.tacita.app/video";

// What to ask of the camera, and what to do with one that has nothing like it.
// It is enough for a face, on a screen that is not all for it.
constexpr char kWish[] = "video/x-raw,width=640,height=480;video/x-raw";
constexpr char kSize[] =
    "width=640,height=[160,640],pixel-aspect-ratio=1/1,framerate=[0/1,30/1]";

// What cannot be drawn or sent in time is not worth keeping.
constexpr char kQueue[] =
    "queue leaky=downstream max-size-buffers=2 max-size-bytes=0 "
    "max-size-time=0";

constexpr char kScreen[] =
    "videoconvert ! video/x-raw,format=RGBA ! "
    "appsink name=screen max-buffers=1 drop=true sync=false";

// Fast rather than small, and one picture out for each one in. When a picture
// must stand alone is decided elsewhere.
constexpr char kEncoder[] =
    "vp8enc name=encoder deadline=1 cpu-used=8 threads=2 lag-in-frames=0 "
    "end-usage=cbr undershoot=95 buffer-initial-size=300 "
    "buffer-optimal-size=300 buffer-size=600 min-quantizer=4 "
    "max-quantizer=56 keyframe-max-dist=100000 target-bitrate=300000";

// The largest picture that the library gives.
constexpr size_t kRoom = 128 * 1024;

// The functions of the Rust library, which Dart has already loaded.
struct Pictures {
  int32_t (*next)() = nullptr;
  void (*show)(const uint8_t *data, size_t length) = nullptr;
  size_t (*take)(uint8_t *data, size_t room) = nullptr;
  void (*start_again)() = nullptr;

  bool complete() const {
    return next != nullptr && show != nullptr && take != nullptr &&
           start_again != nullptr;
  }
};

const Pictures &ThePictures() {
  static const Pictures pictures = [] {
    Pictures found;
    void *library = dlopen("libtacita_app.so", RTLD_NOW);
    if (library == nullptr) {
      g_warning("cannot find the pictures of calls: %s", dlerror());
      return found;
    }
    const auto find = [library](auto *function, const char *name) {
      *function = reinterpret_cast<std::remove_pointer_t<decltype(function)>>(
          dlsym(library, name));
    };
    find(&found.next, "tacita_picture_next");
    find(&found.show, "tacita_picture_show");
    find(&found.take, "tacita_picture_take");
    find(&found.start_again, "tacita_picture_start_again");
    return found;
  }();
  return pictures;
}

// A picture is about to be encoded, in a thread of GStreamer. Most of the times
// nobody wants it.
GstPadProbeReturn OnRaw(GstPad *pad, GstPadProbeInfo *info, gpointer pointer) {
  const int32_t order = ThePictures().next();
  if (order == 0) return GST_PAD_PROBE_DROP;
  GstElement *encoder = GST_ELEMENT(pointer);
  const gint rate = std::abs(order);
  gint now = 0;
  g_object_get(encoder, "target-bitrate", &now, nullptr);
  if (rate != now) g_object_set(encoder, "target-bitrate", rate, nullptr);
  if (order < 0) {
    g_autoptr(GstPad) output = gst_element_get_static_pad(encoder, "src");
    gst_pad_send_event(output, gst_video_event_new_upstream_force_key_unit(
                                   GST_CLOCK_TIME_NONE, FALSE, 0));
  }
  return GST_PAD_PROBE_OK;
}

GstFlowReturn OnEncoded(GstAppSink *sink, gpointer unused) {
  GstSample *sample = gst_app_sink_pull_sample(sink);
  if (sample == nullptr) return GST_FLOW_EOS;
  GstBuffer *buffer = gst_sample_get_buffer(sample);
  GstMapInfo map;
  if (gst_buffer_map(buffer, &map, GST_MAP_READ)) {
    ThePictures().show(map.data, map.size);
    gst_buffer_unmap(buffer, &map);
  }
  gst_sample_unref(sample);
  return GST_FLOW_OK;
}

}  // namespace

Video::Video(FlBinaryMessenger *messenger, FlTextureRegistrar *textures)
    : textures_(textures) {
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  channel_ = fl_method_channel_new(messenger, kChannel, FL_METHOD_CODEC(codec));
  fl_method_channel_set_method_call_handler(channel_, OnCall, this, nullptr);
}

Video::~Video() {
  camera_.pipeline.reset();
  LookAway();
  fl_method_channel_set_method_call_handler(channel_, nullptr, nullptr,
                                            nullptr);
  g_object_unref(channel_);
}

void Video::OnCall(FlMethodChannel *channel, FlMethodCall *call,
                   gpointer self) {
  g_autoptr(FlMethodResponse) response = static_cast<Video *>(self)->Handle(
      fl_method_call_get_name(call), fl_method_call_get_args(call));
  g_autoptr(GError) error = nullptr;
  if (!fl_method_call_respond(call, response, &error)) {
    g_warning("cannot answer: %s", error->message);
  }
}

FlMethodResponse *Video::Handle(const std::string &method, FlValue *arguments) {
  g_autoptr(FlValue) result = nullptr;
  if (method == "allow") {
    // Nobody asks, on a computer.
    result = fl_value_new_bool(true);
  } else if (method == "film") {
    if (Film()) result = fl_value_new_int(camera_.screen->id());
  } else if (method == "stop") {
    camera_.pipeline.reset();
    camera_.screen.reset();
  } else if (method == "look") {
    if (Look()) result = fl_value_new_int(other_.screen->id());
  } else if (method == "lookAway") {
    LookAway();
  } else {
    return FL_METHOD_RESPONSE(fl_method_not_implemented_response_new());
  }
  return FL_METHOD_RESPONSE(fl_method_success_response_new(result));
}

bool Video::Launch(View *view, const std::string &description) {
  // Until it is deleted, the last one draws on the screen.
  view->pipeline.reset();
  view->screen.reset();
  view->told = 0;
  if (!ThePictures().complete()) return false;
  g_autoptr(GError) error = nullptr;
  auto pipeline =
      std::make_unique<Pipeline>(gst_parse_launch(description.c_str(), &error));
  if (error != nullptr) {
    g_warning("cannot use pictures: %s", error->message);
    return false;
  }
  view->screen = std::make_unique<Screen>(textures_);
  g_autoptr(GstElement) sink =
      gst_bin_get_by_name(GST_BIN(pipeline->element()), "screen");
  GstAppSinkCallbacks callbacks = {};
  callbacks.new_sample = OnPicture;
  gst_app_sink_set_callbacks(GST_APP_SINK(sink), &callbacks, view, nullptr);
  view->pipeline = std::move(pipeline);
  return true;
}

GstFlowReturn Video::OnPicture(GstAppSink *sink, gpointer pointer) {
  View *view = static_cast<View *>(pointer);
  GstSample *sample = gst_app_sink_pull_sample(sink);
  if (sample == nullptr) return GST_FLOW_EOS;
  const GstStructure *shape =
      gst_caps_get_structure(gst_sample_get_caps(sample), 0);
  int width = 0, height = 0;
  gst_structure_get_int(shape, "width", &width);
  gst_structure_get_int(shape, "height", &height);
  view->screen->Draw(sample);
  const int64_t size = int64_t{width} << 32 | height;
  if (view->told.exchange(size) != size) {
    // Dart can be told only from the main thread, which reads this.
    gst_element_post_message(
        GST_ELEMENT(sink),
        gst_message_new_application(
            GST_OBJECT(sink),
            gst_structure_new("size", "width", G_TYPE_INT, width, "height",
                              G_TYPE_INT, height, nullptr)));
  }
  return GST_FLOW_OK;
}

void Video::OnMessage(View *view, GstMessage *message) {
  if (GST_MESSAGE_TYPE(message) == GST_MESSAGE_APPLICATION) {
    const GstStructure *shape = gst_message_get_structure(message);
    int width = 0, height = 0;
    gst_structure_get_int(shape, "width", &width);
    gst_structure_get_int(shape, "height", &height);
    FlValue *size = fl_value_new_map();
    fl_value_set_string_take(size, "width", fl_value_new_int(width));
    fl_value_set_string_take(size, "height", fl_value_new_int(height));
    Tell(view->event, size);
  } else if (GST_MESSAGE_TYPE(message) == GST_MESSAGE_ERROR &&
             view == &camera_) {
    // Someone has unplugged it. Dart answers by closing it.
    Tell("broken", fl_value_new_null());
  }
}

bool Video::Film() {
  const std::string description =
      std::string("autovideosrc ! ") + kWish + " ! " + kQueue +
      " ! videoconvert ! videoscale ! video/x-raw,format=I420," + kSize +
      " ! tee name=copies ! " + kQueue + " ! " + kScreen + " copies. ! " +
      kQueue + " ! " + kEncoder +
      " ! appsink name=encoded sync=false async=false";
  if (!Launch(&camera_, description)) return false;
  GstBin *bin = GST_BIN(camera_.pipeline->element());
  g_autoptr(GstElement) encoder = gst_bin_get_by_name(bin, "encoder");
  g_autoptr(GstPad) input = gst_element_get_static_pad(encoder, "sink");
  gst_pad_add_probe(input, GST_PAD_PROBE_TYPE_BUFFER, OnRaw, encoder, nullptr);
  g_autoptr(GstElement) encoded = gst_bin_get_by_name(bin, "encoded");
  GstAppSinkCallbacks callbacks = {};
  callbacks.new_sample = OnEncoded;
  gst_app_sink_set_callbacks(GST_APP_SINK(encoded), &callbacks, nullptr,
                             nullptr);
  // Without a camera GStreamer invents one, after a warning.
  if (!camera_.pipeline->Reach(GST_STATE_PLAYING) ||
      camera_.pipeline->HasComplained()) {
    camera_.pipeline.reset();
    camera_.screen.reset();
    return false;
  }
  camera_.pipeline->Watch(
      [this](GstMessage *message) { OnMessage(&camera_, message); });
  // What was said until now has been lost.
  camera_.told = 0;
  return true;
}

bool Video::Look() {
  LookAway();
  // The library has checked the size. This makes sure again.
  if (!Launch(
          &other_,
          std::string("appsrc name=source is-live=true do-timestamp=true "
                      "format=time caps=video/x-vp8 ! vp8dec max-errors=0 ! "
                      "video/x-raw,width=[1,1280],height=[1,1280] ! ") +
              kScreen)) {
    return false;
  }
  other_.pipeline->Watch(
      [this](GstMessage *message) { OnMessage(&other_, message); });
  gst_element_set_state(other_.pipeline->element(), GST_STATE_PLAYING);
  looking_ = true;
  decoding_ = std::thread([this] { Decode(); });
  return true;
}

void Video::LookAway() {
  looking_ = false;
  // At most a tenth of a second.
  if (decoding_.joinable()) decoding_.join();
  other_.pipeline.reset();
  other_.screen.reset();
}

void Video::Decode() {
  GstElement *pipeline = other_.pipeline->element();
  g_autoptr(GstElement) source =
      gst_bin_get_by_name(GST_BIN(pipeline), "source");
  std::vector<uint8_t> picture(kRoom);
  while (looking_) {
    const size_t length = ThePictures().take(picture.data(), picture.size());
    if (length == 0) continue;
    GstBuffer *buffer =
        gst_buffer_new_memdup(picture.data(), static_cast<gsize>(length));
    if (gst_app_src_push_buffer(GST_APP_SRC(source), buffer) == GST_FLOW_OK) {
      continue;
    }
    // It did not understand one of them, and would refuse all the others.
    gst_element_set_state(pipeline, GST_STATE_READY);
    gst_element_set_state(pipeline, GST_STATE_PLAYING);
    ThePictures().start_again();
  }
}

void Video::Tell(const char *what, FlValue *value) {
  g_autoptr(FlValue) owned = value;
  fl_method_channel_invoke_method(channel_, what, owned, nullptr, nullptr,
                                  nullptr);
}
