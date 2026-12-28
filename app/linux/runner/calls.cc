#include "calls.h"

#include <dlfcn.h>
#include <gst/app/gstappsink.h>
#include <gst/app/gstappsrc.h>
#include <gst/audio/audio-format.h>

#include <cstdint>
#include <utility>

namespace {

constexpr char kChannel[] = "im.tacita.app/calls";
constexpr char kNotification[] = "call";
constexpr char kAnswer[] = "answer-call";
constexpr char kDecline[] = "decline-call";

constexpr char kFormat[] =
    "audio/x-raw,format=" GST_AUDIO_NE(S16) ",rate=48000,channels=1,"
                                            "layout=interleaved";
constexpr int kRate = 48000;
// Samples given to the speaker at once: 10 ms.
constexpr int kStep = kRate / 100;
// How much sound the devices may keep, and how often they exchange it, in
// microseconds. Every bit is heard as a delay.
constexpr gint64 kBuffer = 60 * 1000;
constexpr gint64 kPeriod = 10 * 1000;

// The functions of the Rust library, which Dart has already loaded.
struct Sound {
  void (*record)(const int16_t *samples, size_t count) = nullptr;
  void (*play)(int16_t *samples, size_t count) = nullptr;
};

const Sound &TheSound() {
  static const Sound sound = [] {
    Sound found;
    void *library = dlopen("libtacita_app.so", RTLD_NOW);
    if (library == nullptr) {
      g_warning("cannot find the sound of calls: %s", dlerror());
      return found;
    }
    found.record = reinterpret_cast<decltype(found.record)>(
        dlsym(library, "tacita_sound_record"));
    found.play = reinterpret_cast<decltype(found.play)>(
        dlsym(library, "tacita_sound_play"));
    return found;
  }();
  return sound;
}

// Called with the element that GStreamer has chosen for the device.
void OnDevice(GstChildProxy *parent, GObject *device, gchar *name,
              gpointer unused) {
  if (g_object_class_find_property(G_OBJECT_GET_CLASS(device), "buffer-time")) {
    g_object_set(device, "buffer-time", kBuffer, "latency-time", kPeriod,
                 nullptr);
  }
}

// The speaker wants more, from a thread of GStreamer.
void OnNeed(GstAppSrc *source, guint length, gpointer pointer) {
  uint64_t *played = static_cast<uint64_t *>(pointer);
  GstBuffer *buffer =
      gst_buffer_new_allocate(nullptr, kStep * sizeof(int16_t), nullptr);
  GstMapInfo map;
  if (gst_buffer_map(buffer, &map, GST_MAP_WRITE)) {
    TheSound().play(reinterpret_cast<int16_t *>(map.data), kStep);
    gst_buffer_unmap(buffer, &map);
  }
  GST_BUFFER_PTS(buffer) = gst_util_uint64_scale(*played, GST_SECOND, kRate);
  GST_BUFFER_DURATION(buffer) = gst_util_uint64_scale(kStep, GST_SECOND, kRate);
  *played += kStep;
  gst_app_src_push_buffer(source, buffer);
}

// The microphone has heard something, in a thread of GStreamer.
GstFlowReturn OnHeard(GstAppSink *sink, gpointer unused) {
  GstSample *sample = gst_app_sink_pull_sample(sink);
  if (sample == nullptr) return GST_FLOW_EOS;
  GstBuffer *buffer = gst_sample_get_buffer(sample);
  GstMapInfo map;
  if (gst_buffer_map(buffer, &map, GST_MAP_READ)) {
    TheSound().record(reinterpret_cast<const int16_t *>(map.data),
                      map.size / sizeof(int16_t));
    gst_buffer_unmap(buffer, &map);
  }
  gst_sample_unref(sample);
  return GST_FLOW_OK;
}

// Null if GStreamer lacks a part. One element, which stands for the microphone
// or the speaker, must be called `device`.
std::unique_ptr<Pipeline> Launch(const std::string &description) {
  g_autoptr(GError) error = nullptr;
  auto pipeline =
      std::make_unique<Pipeline>(gst_parse_launch(description.c_str(), &error));
  if (error != nullptr) {
    g_warning("cannot use the sound: %s", error->message);
    return nullptr;
  }
  g_autoptr(GstElement) device =
      gst_bin_get_by_name(GST_BIN(pipeline->element()), "device");
  g_signal_connect(device, "child-added", G_CALLBACK(OnDevice), nullptr);
  return pipeline;
}

const char *Text(FlValue *arguments, const char *key) {
  return fl_value_get_string(fl_value_lookup_string(arguments, key));
}

}  // namespace

Calls::Calls(GApplication *application, FlBinaryMessenger *messenger,
             std::function<void()> show_window)
    : application_(application), show_window_(std::move(show_window)) {
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  channel_ = fl_method_channel_new(messenger, kChannel, FL_METHOD_CODEC(codec));
  fl_method_channel_set_method_call_handler(channel_, OnCall, this, nullptr);

  const std::pair<const char *, GCallback> actions[] = {
      {kAnswer, G_CALLBACK(OnAnswer)}, {kDecline, G_CALLBACK(OnDecline)}};
  for (const auto &[name, callback] : actions) {
    g_autoptr(GSimpleAction) action = g_simple_action_new(name, nullptr);
    g_signal_connect(action, "activate", callback, this);
    g_action_map_add_action(G_ACTION_MAP(application_), G_ACTION(action));
  }
}

Calls::~Calls() {
  Withdraw();
  g_action_map_remove_action(G_ACTION_MAP(application_), kAnswer);
  g_action_map_remove_action(G_ACTION_MAP(application_), kDecline);
  fl_method_channel_set_method_call_handler(channel_, nullptr, nullptr,
                                            nullptr);
  g_object_unref(channel_);
}

void Calls::OnCall(FlMethodChannel *channel, FlMethodCall *call,
                   gpointer pointer) {
  g_autoptr(FlMethodResponse) response = static_cast<Calls *>(pointer)->Handle(
      fl_method_call_get_name(call), fl_method_call_get_args(call));
  g_autoptr(GError) error = nullptr;
  if (!fl_method_call_respond(call, response, &error)) {
    g_warning("cannot answer: %s", error->message);
  }
}

FlMethodResponse *Calls::Handle(const std::string &method, FlValue *arguments) {
  g_autoptr(FlValue) result = nullptr;
  if (method == "allow" || method == "unlock") {
    // Nobody asks, on a computer.
    result = fl_value_new_bool(true);
  } else if (method == "ring") {
    Play();
    if (fl_value_get_bool(fl_value_lookup_string(arguments, "notice"))) {
      Notify(arguments);
    } else {
      Withdraw();
    }
  } else if (method == "start") {
    Withdraw();
    Play();
  } else if (method == "talk") {
    result = fl_value_new_bool(Record());
  } else if (method == "watch") {
    StayOn(fl_value_get_bool(arguments));
  } else if (method == "stop") {
    Withdraw();
    microphone_.reset();
    speaker_.reset();
  } else if (method != "cover") {
    return FL_METHOD_RESPONSE(fl_method_not_implemented_response_new());
  }
  return FL_METHOD_RESPONSE(fl_method_success_response_new(result));
}

void Calls::Notify(FlValue *arguments) {
  g_autoptr(GNotification) notification =
      g_notification_new(Text(arguments, "name"));
  g_notification_set_body(notification, Text(arguments, "body"));
  g_autoptr(GIcon) icon = g_themed_icon_new(APPLICATION_ID);
  g_notification_set_icon(notification, icon);
  g_notification_set_priority(notification, G_NOTIFICATION_PRIORITY_URGENT);
  const std::string prefix = "app.";
  g_notification_add_button(notification, Text(arguments, "decline"),
                            (prefix + kDecline).c_str());
  g_notification_add_button(notification, Text(arguments, "answer"),
                            (prefix + kAnswer).c_str());
  g_application_send_notification(application_, kNotification, notification);
}

void Calls::StayOn(bool on) {
  GtkApplication *application = GTK_APPLICATION(application_);
  if (inhibition_ != 0) gtk_application_uninhibit(application, inhibition_);
  inhibition_ =
      on ? gtk_application_inhibit(
               application, gtk_application_get_active_window(application),
               GTK_APPLICATION_INHIBIT_IDLE, "video call")
         : 0;
}

void Calls::Withdraw() {
  g_application_withdraw_notification(application_, kNotification);
}

void Calls::Play() {
  if (speaker_ != nullptr || TheSound().play == nullptr) return;
  speaker_ =
      Launch(std::string("appsrc name=source format=time max-bytes=") +
             std::to_string(kStep * sizeof(int16_t)) + " caps=" + kFormat +
             " ! audioconvert ! audioresample ! "
             "autoaudiosink name=device");
  if (speaker_ == nullptr) return;
  g_autoptr(GstElement) source =
      gst_bin_get_by_name(GST_BIN(speaker_->element()), "source");
  GstAppSrcCallbacks callbacks = {};
  callbacks.need_data = OnNeed;
  gst_app_src_set_callbacks(
      GST_APP_SRC(source), &callbacks, new uint64_t(0),
      [](gpointer played) { delete static_cast<uint64_t *>(played); });
  // Without a speaker the other person can still hear this one.
  gst_element_set_state(speaker_->element(), GST_STATE_PLAYING);
}

bool Calls::Record() {
  if (microphone_ != nullptr) return true;
  if (TheSound().record == nullptr) return false;
  auto microphone =
      Launch(std::string(
                 "autoaudiosrc name=device ! audioconvert ! audioresample ! ") +
             kFormat + " ! appsink name=sink sync=false async=false");
  if (microphone == nullptr) return false;
  g_autoptr(GstElement) sink =
      gst_bin_get_by_name(GST_BIN(microphone->element()), "sink");
  GstAppSinkCallbacks callbacks = {};
  callbacks.new_sample = OnHeard;
  gst_app_sink_set_callbacks(GST_APP_SINK(sink), &callbacks, nullptr, nullptr);
  if (!microphone->Reach(GST_STATE_PLAYING)) return false;
  // Without a microphone GStreamer records silence, after a warning.
  if (microphone->HasComplained()) return false;
  microphone_ = std::move(microphone);
  return true;
}

void Calls::OnAnswer(GSimpleAction *action, GVariant *unused,
                     gpointer pointer) {
  Calls *self = static_cast<Calls *>(pointer);
  self->show_window_();
  self->Tell("answer");
}

void Calls::OnDecline(GSimpleAction *action, GVariant *unused,
                      gpointer pointer) {
  static_cast<Calls *>(pointer)->Tell("decline");
}

void Calls::Tell(const char *method) {
  fl_method_channel_invoke_method(channel_, method, nullptr, nullptr, nullptr,
                                  nullptr);
}
