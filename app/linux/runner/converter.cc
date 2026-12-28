#include "converter.h"

#include <gst/gst.h>

#include <algorithm>
#include <memory>
#include <set>
#include <string>
#include <utility>

#include "pipeline.h"

namespace {

// The same as in Shrinker.kt. The shortest side, in pixels.
constexpr int kSide = 720;
// A little less than what Tacita can send, because encoders are not exact.
constexpr int64_t kLargest = 56 * 1024 * 1024;
// Bits per second.
constexpr int64_t kSound = 200'000;
constexpr int64_t kBest = 2'500'000;
constexpr int64_t kWorst = 400'000;

// The longest side that player.cc plays.
constexpr int kLongest = 4096;
constexpr int kFramesPerSecond = 60;

// One or the other is in the plugins of most distributions. `unit` is how many
// bits per second is one in `bitrate`.
struct Encoder {
  const char* name;
  const char* before;
  const char* after;
  int unit;
};
constexpr Encoder kEncoders[] = {
    {"x264enc", "x264enc speed-preset=veryfast key-int-max=120 bitrate=",
     " ! video/x-h264,profile=main", 1000},
    {"openh264enc", "openh264enc gop-size=120 bitrate=", " ! h264parse", 1},
};

// What is compressed can wait for the other track: some files keep them apart.
constexpr char kToFile[] =
    " ! queue max-size-buffers=0 max-size-time=0 max-size-bytes=67108864";

class Conversion {
 public:
  explicit Conversion(OnConverted done) : done_(std::move(done)) {}
  ~Conversion() {
    // First, because until then its threads use all the rest.
    if (pipeline_ != nullptr) pipeline_->Stop();
    pipeline_.reset();
    g_object_unref(result_);
  }
  Conversion(const Conversion&) = delete;
  Conversion& operator=(const Conversion&) = delete;

  // It deletes itself when it ends.
  void Start(GFile* source);

 private:
  static gboolean OnFormat(GstElement* reader, GstPad* pad, GstCaps* caps,
                           gpointer self);
  static void OnUnknown(GstElement* reader, GstPad* pad, GstCaps* caps,
                        gpointer self);
  static void OnTrack(GstElement* reader, GstPad* pad, gpointer self);
  static void OnTracks(GstElement* reader, gpointer self);

  bool CanStay(const GstStructure* type) const;
  std::string Describe(const GstStructure* type, GstPad* pad) const;
  int64_t BitsPerSecond(GstPad* pad) const;
  void Fail(const char* why);
  void End(bool converted);

  OnConverted done_;
  std::unique_ptr<Pipeline> pipeline_;
  GOutputStream* result_ = g_memory_output_stream_new_resizable();
  int64_t size_ = 0;
  // Files of this kind do not say when each picture has to be decoded, and the
  // new one must.
  bool matroska_ = false;
  bool ended_ = false;
  // Tracks are found one at a time, in a thread of GStreamer.
  std::set<std::string> found_;
};

void Conversion::Start(GFile* source) {
  g_autoptr(GError) error = nullptr;
  g_autoptr(GFileInfo) info =
      g_file_query_info(source, G_FILE_ATTRIBUTE_STANDARD_SIZE,
                        G_FILE_QUERY_INFO_NONE, nullptr, &error);
  g_autoptr(GFileInputStream) stream =
      info == nullptr ? nullptr : g_file_read(source, nullptr, &error);
  if (stream == nullptr) {
    g_warning("cannot read the video: %s", error->message);
    return End(false);
  }
  size_ = g_file_info_get_size(info);

  // Decoders of graphic cards write where the encoder may not read.
  pipeline_ = std::make_unique<Pipeline>(gst_parse_launch(
      "giostreamsrc name=source ! decodebin name=reader force-sw-decoders=true "
      "mp4mux name=writer ! giostreamsink name=result sync=false",
      &error));
  if (error != nullptr) {
    g_warning("cannot convert: %s", error->message);
    return End(false);
  }
  GstBin* bin = GST_BIN(pipeline_->element());
  g_autoptr(GstElement) from = gst_bin_get_by_name(bin, "source");
  g_object_set(from, "stream", stream, nullptr);
  g_autoptr(GstElement) to = gst_bin_get_by_name(bin, "result");
  g_object_set(to, "stream", result_, nullptr);
  g_autoptr(GstElement) reader = gst_bin_get_by_name(bin, "reader");
  g_signal_connect(reader, "autoplug-continue", G_CALLBACK(OnFormat), this);
  g_signal_connect(reader, "unknown-type", G_CALLBACK(OnUnknown), this);
  g_signal_connect(reader, "pad-added", G_CALLBACK(OnTrack), this);
  g_signal_connect(reader, "no-more-pads", G_CALLBACK(OnTracks), this);

  pipeline_->Watch([this](GstMessage* message) {
    if (GST_MESSAGE_TYPE(message) == GST_MESSAGE_EOS) {
      End(true);
    } else if (GST_MESSAGE_TYPE(message) == GST_MESSAGE_ERROR) {
      g_autoptr(GError) error = nullptr;
      gst_message_parse_error(message, &error, nullptr);
      g_warning("cannot convert: %s", error->message);
      End(false);
    }
  });
  gst_element_set_state(pipeline_->element(), GST_STATE_PLAYING);
}

// Whether every device can already play a track with this format.
bool Conversion::CanStay(const GstStructure* type) const {
  const char* format = gst_structure_get_string(type, "stream-format");
  const char* profile = gst_structure_get_string(type, "profile");
  if (format == nullptr || profile == nullptr) return false;
  if (gst_structure_has_name(type, "audio/mpeg")) {
    int version = 0;
    gst_structure_get_int(type, "mpegversion", &version);
    return version == 4 && g_str_equal(format, "raw") &&
           g_str_equal(profile, "lc");
  }
  static const char* const kProfiles[] = {
      "constrained-baseline", "baseline", "main", "constrained-high",
      "progressive-high",     "high",     nullptr};
  int width = 0, height = 0;
  gst_structure_get_int(type, "width", &width);
  gst_structure_get_int(type, "height", &height);
  return gst_structure_has_name(type, "video/x-h264") && !matroska_ &&
         g_str_equal(format, "avc") && g_strv_contains(kProfiles, profile) &&
         size_ <= kLargest && std::max(width, height) <= kLongest;
}

// Whether the camera was not held upright. The new file cannot say it, so the
// pictures have to be turned.
bool IsTurned(GstPad* pad) {
  for (guint index = 0;; index++) {
    g_autoptr(GstEvent) event =
        gst_pad_get_sticky_event(pad, GST_EVENT_TAG, index);
    if (event == nullptr) return false;
    GstTagList* tags = nullptr;
    gst_event_parse_tag(event, &tags);
    g_autofree char* turned = nullptr;
    if (gst_tag_list_get_string(tags, GST_TAG_IMAGE_ORIENTATION, &turned)) {
      return !g_str_equal(turned, "rotate-0");
    }
  }
}

// Tells whether to go on decoding.
gboolean Conversion::OnFormat(GstElement* reader, GstPad* pad, GstCaps* caps,
                              gpointer self) {
  Conversion* conversion = static_cast<Conversion*>(self);
  const GstStructure* type = gst_caps_get_structure(caps, 0);
  // The file itself comes first.
  if (gst_structure_has_name(type, "video/x-matroska") ||
      gst_structure_has_name(type, "video/webm")) {
    conversion->matroska_ = true;
  }
  return !conversion->CanStay(type);
}

void Conversion::OnUnknown(GstElement* reader, GstPad* pad, GstCaps* caps,
                           gpointer self) {
  const char* name = gst_structure_get_name(gst_caps_get_structure(caps, 0));
  // Subtitles and the like are left out anyway.
  if (!g_str_has_prefix(name, "video/") && !g_str_has_prefix(name, "audio/")) {
    return;
  }
  static_cast<Conversion*>(self)->Fail(name);
}

void Conversion::OnTrack(GstElement* reader, GstPad* pad, gpointer pointer) {
  Conversion* self = static_cast<Conversion*>(pointer);
  g_autoptr(GstCaps) caps = gst_pad_get_current_caps(pad);
  if (caps == nullptr) return;
  const GstStructure* type = gst_caps_get_structure(caps, 0);
  const std::string name = gst_structure_get_name(type);
  const std::string kind = name.substr(0, name.find('/'));
  // The first of each, as every player does.
  if (kind != "video" && kind != "audio") return;
  if (!self->found_.insert(kind).second) return;

  g_autoptr(GError) error = nullptr;
  GstElement* track = gst_parse_bin_from_description(
      self->Describe(type, pad).c_str(), TRUE, &error);
  if (error != nullptr) {
    if (track != nullptr) gst_object_unref(track);
    return self->Fail(error->message);
  }
  GstBin* bin = GST_BIN(self->pipeline_->element());
  gst_bin_add(bin, track);
  g_autoptr(GstElement) writer = gst_bin_get_by_name(bin, "writer");
  g_autoptr(GstPad) input = gst_element_get_static_pad(track, "sink");
  const bool linked =
      gst_element_link_pads(track, "src", writer, (kind + "_%u").c_str()) &&
      gst_pad_link(pad, input) == GST_PAD_LINK_OK;
  if (!linked) return self->Fail("tracks do not fit");
  gst_element_sync_state_with_parent(track);
}

void Conversion::OnTracks(GstElement* reader, gpointer pointer) {
  Conversion* self = static_cast<Conversion*>(pointer);
  if (self->found_.count("video") == 0) self->Fail("nothing to see");
}

// What makes a track ready to be written.
std::string Conversion::Describe(const GstStructure* type, GstPad* pad) const {
  if (gst_structure_has_name(type, "audio/x-raw")) {
    return "audioconvert ! audioresample ! "
           "audio/x-raw,rate=[8000,48000],channels=[1,2] ! "
           "avenc_aac bitrate=128000" +
           std::string(kToFile);
  }
  const bool raw = gst_structure_has_name(type, "video/x-raw");
  // Only now it is known.
  const bool turned =
      gst_structure_has_name(type, "video/x-h264") && IsTurned(pad);
  if (!raw && !turned) return std::string("identity") + kToFile;
  int width = 0, height = 0, wide = 1, tall = 1, frames = 0, seconds = 1;
  gst_structure_get_int(type, "width", &width);
  gst_structure_get_int(type, "height", &height);
  // Old formats have points that are not square.
  gst_structure_get_fraction(type, "pixel-aspect-ratio", &wide, &tall);
  gst_structure_get_fraction(type, "framerate", &frames, &seconds);
  const double across = static_cast<double>(width) * wide / tall;
  const double shortest = std::min<double>(across, height);
  const double scale = std::min(1.0, kSide / std::max(shortest, 1.0));
  // Encoders want even numbers.
  const auto even = [scale](double length) {
    return std::to_string(
        std::max(2, static_cast<int>(length * scale / 2) * 2));
  };
  // Some files do not say how many there are, or are wrong.
  const bool usual = frames > 0 && frames <= kFramesPerSecond * seconds;
  const std::string rate =
      usual ? std::to_string(frames) + "/" + std::to_string(seconds) : "30/1";

  std::string encode = "x264enc";  // It is missing: the error says so.
  for (const Encoder& encoder : kEncoders) {
    g_autoptr(GstElementFactory) factory =
        gst_element_factory_find(encoder.name);
    if (factory == nullptr) continue;
    encode = encoder.before +
             std::to_string(BitsPerSecond(pad) / encoder.unit) + encoder.after;
    break;
  }
  return std::string(raw ? "" : "avdec_h264 ! ") +
         "deinterlace ! videorate ! videoconvert ! videoscale "
         "add-borders=false ! video/x-raw,format=I420,width=" +
         even(across) + ",height=" + even(height) +
         ",pixel-aspect-ratio=1/1,framerate=" + rate +
         " ! videoflip method=automatic ! " + encode + kToFile;
}

// As good as possible, but that fits, and never more than it was.
int64_t Conversion::BitsPerSecond(GstPad* pad) const {
  gint64 duration = 0;
  if (!gst_pad_query_duration(pad, GST_FORMAT_TIME, &duration)) return kBest;
  const int64_t seconds = duration / GST_SECOND + 1;
  const int64_t fitting = kLargest * 8 / seconds - kSound;
  const int64_t before = size_ * 8 / seconds;
  return std::max(std::min({kBest, before, fitting}), kWorst);
}

// From any thread.
void Conversion::Fail(const char* why) {
  g_autoptr(GError) error =
      g_error_new_literal(GST_STREAM_ERROR, GST_STREAM_ERROR_FAILED, why);
  GstElement* element = pipeline_->element();
  gst_element_post_message(
      element, gst_message_new_error(GST_OBJECT(element), error, nullptr));
}

void Conversion::End(bool converted) {
  if (ended_) return;
  ended_ = true;
  g_autoptr(GBytes) result = nullptr;
  if (converted) {
    g_output_stream_close(result_, nullptr, nullptr);
    result =
        g_memory_output_stream_steal_as_bytes(G_MEMORY_OUTPUT_STREAM(result_));
  }
  done_(result);
  // Later, because the pipeline may be the one that calls.
  g_idle_add_once([](gpointer self) { delete static_cast<Conversion*>(self); },
                  this);
}

}  // namespace

void ConvertVideo(GFile* source, OnConverted done) {
  (new Conversion(std::move(done)))->Start(source);
}
