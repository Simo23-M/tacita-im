#include "recorder.h"

#include <gst/app/gstappsink.h>

#include <cmath>
#include <string>

namespace {

constexpr char kChannel[] = "im.tacita.app/recorder";
// How often the level is told: the same as in Dart.
constexpr GstClockTime kInterval = 100 * GST_MSECOND;
// How much sound can wait for a busy computer, in microseconds, instead of
// being lost. Usually it is a fifth of a second.
constexpr gint64 kBuffer = 3 * G_USEC_PER_SEC;
// How long to wait for what is still inside at the end.
constexpr GstClockTime kPatience = 3 * GST_SECOND;

// Called with the element that GStreamer has chosen for the microphone.
void OnSource(GstChildProxy* parent, GObject* source, gchar* name,
              gpointer unused) {
  if (g_object_class_find_property(G_OBJECT_GET_CLASS(source), "buffer-time")) {
    g_object_set(source, "buffer-time", kBuffer, nullptr);
  }
}

}  // namespace

Recorder::Recorder(FlBinaryMessenger* messenger) {
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  channel_ = fl_method_channel_new(messenger, kChannel, FL_METHOD_CODEC(codec));
  fl_method_channel_set_method_call_handler(channel_, OnCall, this, nullptr);
}

Recorder::~Recorder() {
  fl_method_channel_set_method_call_handler(channel_, nullptr, nullptr,
                                            nullptr);
  g_object_unref(channel_);
}

void Recorder::OnCall(FlMethodChannel* channel, FlMethodCall* call,
                      gpointer pointer) {
  Recorder* self = static_cast<Recorder*>(pointer);
  const std::string method = fl_method_call_get_name(call);
  g_autoptr(FlMethodResponse) response = nullptr;
  if (method == "start" || method == "finish") {
    g_autoptr(FlValue) result =
        method == "start" ? fl_value_new_bool(self->Start()) : self->Finish();
    response = FL_METHOD_RESPONSE(fl_method_success_response_new(result));
  } else {
    response = FL_METHOD_RESPONSE(fl_method_not_implemented_response_new());
  }
  g_autoptr(GError) error = nullptr;
  if (!fl_method_call_respond(call, response, &error)) {
    g_warning("cannot answer: %s", error->message);
  }
}

bool Recorder::Start() {
  const std::string description =
      "autoaudiosrc name=source ! queue ! audioconvert ! audioresample ! "
      "audio/x-raw,rate=48000,channels=1 ! level interval=" +
      std::to_string(kInterval) +
      " ! opusenc bitrate=24000 audio-type=voice ! oggmux ! "
      "appsink name=sink sync=false async=false";
  g_autoptr(GError) error = nullptr;
  pipeline_ =
      std::make_unique<Pipeline>(gst_parse_launch(description.c_str(), &error));
  if (error != nullptr) g_warning("cannot record: %s", error->message);
  if (error != nullptr) {
    pipeline_.reset();
    return false;
  }
  g_autoptr(GstElement) source =
      gst_bin_get_by_name(GST_BIN(pipeline_->element()), "source");
  g_signal_connect(source, "child-added", G_CALLBACK(OnSource), nullptr);
  bool started = pipeline_->Reach(GST_STATE_PLAYING);
  if (started) {
    // Without a microphone GStreamer records silence, after a warning.
    g_autoptr(GstBus) bus = gst_element_get_bus(pipeline_->element());
    g_autoptr(GstMessage) warning = gst_bus_pop_filtered(
        bus,
        static_cast<GstMessageType>(GST_MESSAGE_WARNING | GST_MESSAGE_ERROR));
    started = warning == nullptr;
  }
  if (!started) {
    pipeline_.reset();
    return false;
  }
  pipeline_->Watch([this](GstMessage* message) { OnMessage(message); });
  return true;
}

FlValue* Recorder::Finish() {
  if (pipeline_ == nullptr) return nullptr;
  // What is still inside comes out before the end.
  gst_element_send_event(pipeline_->element(), gst_event_new_eos());
  g_autoptr(GstElement) sink =
      gst_bin_get_by_name(GST_BIN(pipeline_->element()), "sink");
  g_autoptr(GByteArray) data = g_byte_array_new();
  while (GstSample* sample =
             gst_app_sink_try_pull_sample(GST_APP_SINK(sink), kPatience)) {
    GstBuffer* buffer = gst_sample_get_buffer(sample);
    GstMapInfo map;
    if (gst_buffer_map(buffer, &map, GST_MAP_READ)) {
      g_byte_array_append(data, map.data, map.size);
      gst_buffer_unmap(buffer, &map);
    }
    gst_sample_unref(sample);
  }
  pipeline_.reset();
  return fl_value_new_uint8_list(data->data, data->len);
}

void Recorder::OnMessage(GstMessage* message) {
  const GstStructure* level = gst_message_get_structure(message);
  if (level == nullptr || !gst_structure_has_name(level, "level")) return;
  const GValue* peaks = gst_structure_get_value(level, "peak");
  G_GNUC_BEGIN_IGNORE_DEPRECATIONS
  GValueArray* channels = static_cast<GValueArray*>(g_value_get_boxed(peaks));
  const double decibels =
      g_value_get_double(g_value_array_get_nth(channels, 0));
  G_GNUC_END_IGNORE_DEPRECATIONS
  g_autoptr(FlValue) strength = fl_value_new_float(std::pow(10, decibels / 20));
  fl_method_channel_invoke_method(channel_, "level", strength, nullptr, nullptr,
                                  nullptr);
}
