#include "system.h"

#include <glib/gstdio.h>

#include <utility>

#include "files.h"

namespace {

constexpr char kChannel[] = "im.tacita.app/system";
constexpr char kOpenChat[] = "open-chat";

std::string AutostartPath() {
  g_autofree gchar* path = g_build_filename(
      g_get_user_config_dir(), "autostart", APPLICATION_ID ".desktop", nullptr);
  return path;
}

// Quoted as the Desktop Entry Specification wants.
std::string QuoteForExec(const std::string& path) {
  std::string quoted = "\"";
  for (char c : path) {
    if (c == '"' || c == '`' || c == '$' || c == '\\') quoted += '\\';
    if (c == '%') quoted += '%';
    quoted += c;
  }
  return quoted + '"';
}

// Empty if it is missing or of another type.
std::string Text(FlValue* arguments, const char* key) {
  FlValue* value = fl_value_lookup_string(arguments, key);
  if (value == nullptr || fl_value_get_type(value) != FL_VALUE_TYPE_STRING) {
    return "";
  }
  return fl_value_get_string(value);
}

bool OpenLink(const char* link) {
  g_autoptr(GError) error = nullptr;
  if (g_app_info_launch_default_for_uri(link, nullptr, &error)) return true;
  g_warning("cannot open a link: %s", error->message);
  return false;
}

// Such as "Debian GNU/Linux 13 (trixie), x11".
std::string Describe() {
  g_autofree gchar* name = g_get_os_info(G_OS_INFO_KEY_PRETTY_NAME);
  const gchar* session = g_getenv("XDG_SESSION_TYPE");
  return std::string(name != nullptr ? name : "Linux") + ", " +
         (session != nullptr ? session : "?");
}

}  // namespace

System::System(GApplication* application, FlBinaryMessenger* messenger,
               std::function<void()> show_window)
    : application_(application), show_window_(std::move(show_window)) {
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  channel_ = fl_method_channel_new(messenger, kChannel, FL_METHOD_CODEC(codec));
  fl_method_channel_set_method_call_handler(channel_, OnCall, this, nullptr);

  // The program may have been moved since it was turned on.
  if (StaysRunning()) SetStaysRunning(true);

  g_autoptr(GSimpleAction) open =
      g_simple_action_new(kOpenChat, G_VARIANT_TYPE_STRING);
  g_signal_connect(open, "activate", G_CALLBACK(OnOpenChat), this);
  g_action_map_add_action(G_ACTION_MAP(application_), G_ACTION(open));
}

System::~System() {
  g_action_map_remove_action(G_ACTION_MAP(application_), kOpenChat);
  fl_method_channel_set_method_call_handler(channel_, nullptr, nullptr,
                                            nullptr);
  g_object_unref(channel_);
}

bool System::StaysRunning() {
  g_autoptr(GKeyFile) file = g_key_file_new();
  if (!g_key_file_load_from_file(file, AutostartPath().c_str(), G_KEY_FILE_NONE,
                                 nullptr)) {
    return false;
  }
  // How desktops turn a program off without deleting its file. A missing key
  // counts as false, which is right for the first and not for the second.
  constexpr char kEnabled[] = "X-GNOME-Autostart-enabled";
  const gchar* group = G_KEY_FILE_DESKTOP_GROUP;
  bool hidden = g_key_file_get_boolean(file, group,
                                       G_KEY_FILE_DESKTOP_KEY_HIDDEN, nullptr);
  bool disabled = g_key_file_has_key(file, group, kEnabled, nullptr) &&
                  !g_key_file_get_boolean(file, group, kEnabled, nullptr);
  return !hidden && !disabled;
}

void System::SetStaysRunning(bool on) {
  const std::string path = AutostartPath();
  if (!on) {
    g_remove(path.c_str());
    return;
  }
  g_autoptr(GError) error = nullptr;
  g_autofree gchar* program = g_file_read_link("/proc/self/exe", &error);
  if (program != nullptr) {
    const std::string command = QuoteForExec(program) + " --background";
    g_autoptr(GKeyFile) file = g_key_file_new();
    const gchar* group = G_KEY_FILE_DESKTOP_GROUP;
    g_key_file_set_string(file, group, G_KEY_FILE_DESKTOP_KEY_TYPE,
                          G_KEY_FILE_DESKTOP_TYPE_APPLICATION);
    g_key_file_set_string(file, group, G_KEY_FILE_DESKTOP_KEY_NAME, "Tacita");
    g_key_file_set_string(file, group, G_KEY_FILE_DESKTOP_KEY_ICON,
                          APPLICATION_ID);
    g_key_file_set_string(file, group, G_KEY_FILE_DESKTOP_KEY_EXEC,
                          command.c_str());
    g_autofree gchar* folder = g_path_get_dirname(path.c_str());
    g_mkdir_with_parents(folder, 0700);
    g_key_file_save_to_file(file, path.c_str(), &error);
  }
  // The person sees the switch go back to off.
  if (error != nullptr)
    g_warning("cannot start with the session: %s", error->message);
}

void System::OnCall(FlMethodChannel* channel, FlMethodCall* call,
                    gpointer pointer) {
  System* self = static_cast<System*>(pointer);
  const std::string method = fl_method_call_get_name(call);
  // These answer later. There may be no window, but then nobody can ask.
  GtkWindow* window =
      gtk_application_get_active_window(GTK_APPLICATION(self->application_));
  if (method == "pick") return Pick(window, call);
  if (method == "pickFile") return PickAny(window, call);
  if (method == "saveFile") return SaveFile(window, call);
  if (method == "saveCopy") return SaveCopy(window, call);
  if (method == "pickCopy") return PickCopy(window, call);
  g_autoptr(FlMethodResponse) response =
      self->Handle(method, fl_method_call_get_args(call));
  g_autoptr(GError) error = nullptr;
  if (!fl_method_call_respond(call, response, &error)) {
    g_warning("cannot answer: %s", error->message);
  }
}

FlMethodResponse* System::Handle(const std::string& method,
                                 FlValue* arguments) {
  g_autoptr(FlValue) result = nullptr;
  if (method == "status" || method == "turnOn" || method == "turnOff") {
    if (method != "status") SetStaysRunning(method == "turnOn");
    result = fl_value_new_map();
    fl_value_set_string_take(result, "on", fl_value_new_bool(StaysRunning()));
    // Nothing here stands in the way, or lets a program find out.
    fl_value_set_string_take(result, "allowed", fl_value_new_bool(true));
    fl_value_set_string_take(result, "battery", fl_value_new_bool(true));
  } else if (method == "takeOpened") {
    if (!opened_.empty()) result = fl_value_new_string(opened_.c_str());
    opened_.clear();
  } else if (method == "copyPath") {
    result = fl_value_new_string(NewCopy().c_str());
  } else if (method == "dropCopy") {
    NewCopy();
  } else if (method == "openLink") {
    result = fl_value_new_bool(OpenLink(fl_value_get_string(arguments)));
  } else if (method == "describe") {
    result = fl_value_new_string(Describe().c_str());
  } else if (method == "notify") {
    Notify(arguments);
  } else if (method == "hideFromCapture") {
    // Neither X11 nor Wayland let a window ask for it.
  } else if (method == "cancel") {
    g_application_withdraw_notification(application_,
                                        fl_value_get_string(arguments));
  } else {
    return FL_METHOD_RESPONSE(fl_method_not_implemented_response_new());
  }
  return FL_METHOD_RESPONSE(fl_method_success_response_new(result));
}

void System::Notify(FlValue* arguments) {
  const std::string chat = Text(arguments, "chat");
  g_autoptr(GNotification) notification =
      g_notification_new(Text(arguments, "title").c_str());
  g_notification_set_body(notification, Text(arguments, "body").c_str());
  g_autoptr(GIcon) icon = g_themed_icon_new(APPLICATION_ID);
  g_notification_set_icon(notification, icon);
  FlValue* alert = fl_value_lookup_string(arguments, "alert");
  g_notification_set_priority(notification, fl_value_get_bool(alert)
                                                ? G_NOTIFICATION_PRIORITY_NORMAL
                                                : G_NOTIFICATION_PRIORITY_LOW);
  const std::string action = std::string("app.") + kOpenChat;
  g_notification_set_default_action_and_target(notification, action.c_str(),
                                               "s", chat.c_str());
  // The same id replaces the previous notification of the chat.
  g_application_send_notification(application_, chat.c_str(), notification);
}

void System::OnOpenChat(GSimpleAction* action, GVariant* chat,
                        gpointer pointer) {
  System* self = static_cast<System*>(pointer);
  self->opened_ = g_variant_get_string(chat, nullptr);
  self->show_window_();
  fl_method_channel_invoke_method(self->channel_, "opened", nullptr, nullptr,
                                  nullptr, nullptr);
}
