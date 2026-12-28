#include "pipeline.h"

#include <utility>

namespace {

constexpr GstClockTime kPatience = 3 * GST_SECOND;

}  // namespace

Pipeline::~Pipeline() {
  if (watch_ != 0) g_source_remove(watch_);
  Stop();
  if (element_ != nullptr) gst_object_unref(element_);
}

void Pipeline::Stop() {
  if (element_ != nullptr) gst_element_set_state(element_, GST_STATE_NULL);
}

bool Pipeline::Reach(GstState state) {
  if (element_ == nullptr) return false;
  gst_element_set_state(element_, state);
  switch (gst_element_get_state(element_, nullptr, nullptr, kPatience)) {
    case GST_STATE_CHANGE_SUCCESS:
    case GST_STATE_CHANGE_NO_PREROLL:
      return true;
    default:
      return false;
  }
}

bool Pipeline::HasComplained() {
  g_autoptr(GstBus) bus = gst_element_get_bus(element_);
  g_autoptr(GstMessage) complaint = gst_bus_pop_filtered(
      bus,
      static_cast<GstMessageType>(GST_MESSAGE_WARNING | GST_MESSAGE_ERROR));
  return complaint != nullptr;
}

bool Pipeline::WaitForAnnouncement() {
  g_autoptr(GstBus) bus = gst_element_get_bus(element_);
  g_autoptr(GstMessage) message = gst_bus_timed_pop_filtered(
      bus, kPatience,
      static_cast<GstMessageType>(GST_MESSAGE_APPLICATION | GST_MESSAGE_ERROR));
  return message != nullptr &&
         GST_MESSAGE_TYPE(message) == GST_MESSAGE_APPLICATION;
}

void Pipeline::Announce() {
  GstMessage *message = gst_message_new_application(
      GST_OBJECT(element_), gst_structure_new_empty("announcement"));
  gst_element_post_message(element_, message);
}

void Pipeline::Watch(OnMessage on_message) {
  on_message_ = std::move(on_message);
  g_autoptr(GstBus) bus = gst_element_get_bus(element_);
  watch_ = gst_bus_add_watch(bus, OnBusMessage, this);
}

gboolean Pipeline::OnBusMessage(GstBus *bus, GstMessage *message,
                                gpointer self) {
  static_cast<Pipeline *>(self)->on_message_(message);
  return G_SOURCE_CONTINUE;
}
