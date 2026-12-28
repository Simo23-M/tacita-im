#ifndef RUNNER_PIPELINE_H_
#define RUNNER_PIPELINE_H_

#include <gst/gst.h>

#include <functional>

// A GStreamer pipeline that is running, with what it reports. It stops when it
// is deleted.
class Pipeline {
 public:
  using OnMessage = std::function<void(GstMessage *)>;

  // Takes `element`, which may be null if it could not be made.
  explicit Pipeline(GstElement *element) : element_(element) {}
  ~Pipeline();
  Pipeline(const Pipeline &) = delete;
  Pipeline &operator=(const Pipeline &) = delete;

  GstElement *element() const { return element_; }

  // Reaches `state`, and tells whether it can. It waits for a device that does
  // not answer, but not for long.
  bool Reach(GstState state);

  // Ends its threads, which may be using whoever owns it: a pointer to this
  // stops being valid before this is deleted.
  void Stop();

  // Whether it has reported a warning or an error that nobody has read yet.
  bool HasComplained();

  // Waits until `Announce` is called, and tells whether it was. An error of the
  // pipeline ends the wait.
  bool WaitForAnnouncement();

  // From any thread.
  void Announce();

  // Calls `on_message` from now on. It must not delete this pipeline.
  void Watch(OnMessage on_message);

 private:
  static gboolean OnBusMessage(GstBus *bus, GstMessage *message, gpointer self);

  GstElement *element_;
  OnMessage on_message_;
  guint watch_ = 0;
};

#endif  // RUNNER_PIPELINE_H_
