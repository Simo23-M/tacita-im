#ifndef RUNNER_SYSTEM_H_
#define RUNNER_SYSTEM_H_

#include <flutter_linux/flutter_linux.h>
#include <gtk/gtk.h>

#include <functional>
#include <string>

// What only the desktop can do: notifications, and running without a window.
// Dart's side is lib/src/system.dart, and Android's is Bridge.kt.
class System {
 public:
  // `show_window` brings the window in front of the person.
  System(GApplication* application, FlBinaryMessenger* messenger,
         std::function<void()> show_window);
  ~System();
  System(const System&) = delete;
  System& operator=(const System&) = delete;

  // Whether Tacita starts with the session and goes on when its window is
  // closed. There is no other setting: the file that starts it is the only
  // record, so turning it off in the desktop's own settings works too.
  static bool StaysRunning();

 private:
  static void OnCall(FlMethodChannel* channel, FlMethodCall* call,
                     gpointer self);
  static void OnOpenChat(GSimpleAction* action, GVariant* chat, gpointer self);
  static void SetStaysRunning(bool on);

  FlMethodResponse* Handle(const std::string& method, FlValue* arguments);
  void Notify(FlValue* arguments);

  GApplication* application_;
  std::function<void()> show_window_;
  FlMethodChannel* channel_;
  // The chat of the notification that was clicked, until Dart asks for it.
  std::string opened_;
};

#endif  // RUNNER_SYSTEM_H_
