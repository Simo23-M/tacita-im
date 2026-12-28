#include "my_application.h"

#include <flutter_linux/flutter_linux.h>

#include "calls.h"
#include "flutter/generated_plugin_registrant.h"
#include "player.h"
#include "recorder.h"
#include "system.h"
#include "video.h"

struct _MyApplication {
  GtkApplication parent_instance;
  // The only window. It exists also while nobody sees it.
  GtkWindow *window;
  System *system;
  Player *player;
  Recorder *recorder;
  Calls *calls;
  Video *video;
  FlBasicMessageChannel *lifecycle;
  // Started with the session: show nothing until asked.
  gboolean in_background;
};

G_DEFINE_TYPE(MyApplication, my_application, GTK_TYPE_APPLICATION)

static void show_window(MyApplication *self) {
  self->in_background = FALSE;
  gtk_window_present(self->window);
}

// Called when first Flutter frame received.
static void first_frame_cb(MyApplication *self) {
  if (!self->in_background) show_window(self);
}

// Tells Flutter whether the window has the focus. Flutter's own answer comes
// from the window manager, and with some, such as Openbox, it is always yes:
// the messages that arrive would be marked as read, without a notification.
static void send_focus(MyApplication *self) {
  GdkWindow *surface = gtk_widget_get_window(GTK_WIDGET(self->window));
  constexpr int kHidden =
      GDK_WINDOW_STATE_WITHDRAWN | GDK_WINDOW_STATE_ICONIFIED;
  // Flutter gets this one right.
  if (surface == nullptr || (gdk_window_get_state(surface) & kHidden)) return;
  g_autoptr(FlValue) state = fl_value_new_string(
      gtk_window_is_active(self->window) ? "AppLifecycleState.resumed"
                                         : "AppLifecycleState.inactive");
  fl_basic_message_channel_send(self->lifecycle, state, nullptr, nullptr,
                                nullptr);
}

static gboolean window_state_cb(MyApplication *self) {
  send_focus(self);
  return FALSE;
}

static gboolean close_cb(GtkWidget *window, GdkEvent *event, gpointer self) {
  if (!System::StaysRunning()) return FALSE;  // Closes, and the program ends.
  gtk_widget_hide(window);
  return TRUE;
}

static void create_window(MyApplication *self) {
  self->window = GTK_WINDOW(gtk_application_window_new(GTK_APPLICATION(self)));
  g_object_add_weak_pointer(G_OBJECT(self->window),
                            reinterpret_cast<gpointer *>(&self->window));
  gtk_window_set_title(self->window, "Tacita");
  gtk_window_set_icon_name(self->window, APPLICATION_ID);
  gtk_window_set_default_size(self->window, 1000, 700);
  g_signal_connect(self->window, "delete-event", G_CALLBACK(close_cb), self);

  g_autoptr(FlDartProject) project = fl_dart_project_new();
  FlView *view = fl_view_new(project);
  gtk_widget_set_size_request(GTK_WIDGET(view), 360, 480);
  gtk_widget_show(GTK_WIDGET(view));
  gtk_container_add(GTK_CONTAINER(self->window), GTK_WIDGET(view));

  // Show the window when Flutter renders.
  // Requires the view to be realized so we can start rendering.
  g_signal_connect_swapped(view, "first-frame", G_CALLBACK(first_frame_cb),
                           self);
  gtk_widget_realize(GTK_WIDGET(view));

  fl_register_plugins(FL_PLUGIN_REGISTRY(view));
  FlBinaryMessenger *messenger =
      fl_engine_get_binary_messenger(fl_view_get_engine(view));
  self->system =
      new System(G_APPLICATION(self), messenger, [self] { show_window(self); });

  gst_init(nullptr, nullptr);
  self->player = new Player(
      messenger, fl_engine_get_texture_registrar(fl_view_get_engine(view)));
  self->recorder = new Recorder(messenger);
  self->calls =
      new Calls(G_APPLICATION(self), messenger, [self] { show_window(self); });

  self->video = new Video(
      messenger, fl_engine_get_texture_registrar(fl_view_get_engine(view)));

  g_autoptr(FlStringCodec) codec = fl_string_codec_new();
  self->lifecycle = fl_basic_message_channel_new(messenger, "flutter/lifecycle",
                                                 FL_MESSAGE_CODEC(codec));
  // After Flutter's own handler, to have the last word.
  g_signal_connect_object(
      self->window, "window-state-event", G_CALLBACK(window_state_cb), self,
      static_cast<GConnectFlags>(G_CONNECT_SWAPPED | G_CONNECT_AFTER));
  g_signal_connect_object(self->window, "notify::is-active",
                          G_CALLBACK(send_focus), self, G_CONNECT_SWAPPED);

  gtk_widget_grab_focus(GTK_WIDGET(view));
}

// Implements GApplication::activate. Runs again when Tacita is started while it
// is already running.
static void my_application_activate(GApplication *application) {
  MyApplication *self = MY_APPLICATION(application);
  if (self->window == nullptr) {
    create_window(self);
  } else {
    show_window(self);
  }
}

// Implements GApplication::local_command_line.
static gboolean my_application_local_command_line(GApplication *application,
                                                  gchar ***arguments,
                                                  int *exit_status) {
  MyApplication *self = MY_APPLICATION(application);
  const gchar *const *options = *arguments;
  self->in_background = g_strv_contains(options, "--background");
  gboolean quit = g_strv_contains(options, "--quit");

  g_autoptr(GError) error = nullptr;
  if (!g_application_register(application, nullptr, &error)) {
    g_warning("Failed to register: %s", error->message);
    *exit_status = 1;
    return TRUE;
  }
  *exit_status = 0;

  if (!g_application_get_is_remote(application)) {
    if (!quit) g_application_activate(application);
  } else if (quit) {
    // These reach the Tacita that is already running.
    g_action_group_activate_action(G_ACTION_GROUP(application), "quit",
                                   nullptr);
  } else if (!self->in_background) {
    g_application_activate(application);
  }
  return TRUE;
}

static void quit_cb(GSimpleAction *action, GVariant *parameter,
                    gpointer application) {
  g_application_quit(G_APPLICATION(application));
}

// Implements GApplication::startup.
static void my_application_startup(GApplication *application) {
  G_APPLICATION_CLASS(my_application_parent_class)->startup(application);

  g_autoptr(GSimpleAction) quit = g_simple_action_new("quit", nullptr);
  g_signal_connect(quit, "activate", G_CALLBACK(quit_cb), application);
  g_action_map_add_action(G_ACTION_MAP(application), G_ACTION(quit));
  const gchar *const keys[] = {"<Primary>q", nullptr};
  gtk_application_set_accels_for_action(GTK_APPLICATION(application),
                                        "app.quit", keys);
}

// Implements GApplication::shutdown.
static void my_application_shutdown(GApplication *application) {
  MyApplication *self = MY_APPLICATION(application);
  // Before the window, whose engine it talks to.
  delete self->video;
  self->video = nullptr;
  delete self->calls;
  self->calls = nullptr;
  delete self->recorder;
  self->recorder = nullptr;
  delete self->player;
  self->player = nullptr;
  delete self->system;
  self->system = nullptr;
  g_clear_object(&self->lifecycle);
  G_APPLICATION_CLASS(my_application_parent_class)->shutdown(application);
}

static void my_application_class_init(MyApplicationClass *klass) {
  G_APPLICATION_CLASS(klass)->activate = my_application_activate;
  G_APPLICATION_CLASS(klass)->local_command_line =
      my_application_local_command_line;
  G_APPLICATION_CLASS(klass)->startup = my_application_startup;
  G_APPLICATION_CLASS(klass)->shutdown = my_application_shutdown;
}

static void my_application_init(MyApplication *self) {}

MyApplication *my_application_new() {
  // Set the program name to the application ID, which helps various systems
  // like GTK and desktop environments map this running application to its
  // corresponding .desktop file. This ensures better integration by allowing
  // the application to be recognized beyond its binary name.
  g_set_prgname(APPLICATION_ID);

  // Without flags only one copy runs: two would fight over the database.
  return MY_APPLICATION(g_object_new(
      my_application_get_type(), "application-id", APPLICATION_ID, nullptr));
}
