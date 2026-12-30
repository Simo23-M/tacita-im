#include "files.h"

#include <glib/gstdio.h>

#include "converter.h"

namespace {

// No picture is as large, not even those of cameras, and no other file can be
// sent if it is.
constexpr goffset kLargest = 256 * 1024 * 1024;

constexpr char kImages[] = "image/*";
// All of them, but some are not where one would look for them.
constexpr const char* kVideos[] = {
    "video/*",
    "application/mxf",
    "application/vnd.ms-asf",
    "application/vnd.rn-realmedia",
    "application/x-matroska",
};

bool IsVideo(GFileInfo* info) {
  const char* content = g_file_info_get_attribute_string(
      info, G_FILE_ATTRIBUTE_STANDARD_CONTENT_TYPE);
  if (content == nullptr) return false;
  g_autofree char* type = g_content_type_get_mime_type(content);
  if (type == nullptr) return false;
  for (const char* video : kVideos) {
    if (g_pattern_match_simple(video, type)) return true;
  }
  return false;
}

void Answer(FlMethodCall* call, FlMethodResponse* response) {
  g_autoptr(GError) error = nullptr;
  if (!fl_method_call_respond(call, response, &error)) {
    g_warning("cannot answer: %s", error->message);
  }
}

void Succeed(FlMethodCall* call, FlValue* value) {
  g_autoptr(FlMethodResponse) response =
      FL_METHOD_RESPONSE(fl_method_success_response_new(value));
  Answer(call, response);
}

void Fail(FlMethodCall* call, const char* code, const GError* error) {
  g_autoptr(FlMethodResponse) response =
      FL_METHOD_RESPONSE(fl_method_error_response_new(
          code, error == nullptr ? nullptr : error->message, nullptr));
  Answer(call, response);
}

// Shows a dialog that ends by calling `done`, which receives `call` and has to
// release both.
void Show(GtkFileChooserNative* dialog, FlMethodCall* call,
          void (*done)(GtkFileChooserNative*, gint, FlMethodCall*)) {
  gtk_native_dialog_set_modal(GTK_NATIVE_DIALOG(dialog), TRUE);
  g_signal_connect(dialog, "response", G_CALLBACK(done), g_object_ref(call));
  gtk_native_dialog_show(GTK_NATIVE_DIALOG(dialog));
}

// Nothing if it cannot be read, after having said so.
GBytes* Read(GFile* file, GFileInfo* info, FlMethodCall* call) {
  if (g_file_info_get_size(info) > kLargest) {
    Fail(call, "too-large", nullptr);
    return nullptr;
  }
  g_autoptr(GError) error = nullptr;
  GBytes* data = g_file_load_bytes(file, nullptr, nullptr, &error);
  if (data == nullptr) Fail(call, "unreadable", error);
  return data;
}

void OnPicked(GtkFileChooserNative* dialog, gint response, FlMethodCall* held) {
  g_autoptr(GtkFileChooserNative) owned_dialog = dialog;
  g_autoptr(FlMethodCall) call = held;
  if (response != GTK_RESPONSE_ACCEPT) return Succeed(call, nullptr);
  g_autoptr(GFile) file = gtk_file_chooser_get_file(GTK_FILE_CHOOSER(dialog));
  g_autoptr(GError) error = nullptr;
  g_autoptr(GFileInfo) info = g_file_query_info(
      file,
      G_FILE_ATTRIBUTE_STANDARD_SIZE "," G_FILE_ATTRIBUTE_STANDARD_CONTENT_TYPE,
      G_FILE_QUERY_INFO_NONE, nullptr, &error);
  if (info == nullptr) return Fail(call, "unreadable", error);
  if (IsVideo(info)) {
    // Taken by what waits for the new video.
    FlMethodCall* waiting = g_steal_pointer(&call);
    return ConvertVideo(file, [waiting](GBytes* video) {
      g_autoptr(FlMethodCall) call = waiting;
      if (video == nullptr) return Fail(call, "bad-video", nullptr);
      g_autoptr(FlValue) value = fl_value_new_uint8_list_from_bytes(video);
      Succeed(call, value);
    });
  }
  g_autoptr(GBytes) data = Read(file, info, call);
  if (data == nullptr) return;
  g_autoptr(FlValue) value = fl_value_new_uint8_list_from_bytes(data);
  Succeed(call, value);
}

void OnAnyPicked(GtkFileChooserNative* dialog, gint response,
                 FlMethodCall* held) {
  g_autoptr(GtkFileChooserNative) owned_dialog = dialog;
  g_autoptr(FlMethodCall) call = held;
  if (response != GTK_RESPONSE_ACCEPT) return Succeed(call, nullptr);
  g_autoptr(GFile) file = gtk_file_chooser_get_file(GTK_FILE_CHOOSER(dialog));
  g_autoptr(GError) error = nullptr;
  g_autoptr(GFileInfo) info =
      g_file_query_info(file,
                        G_FILE_ATTRIBUTE_STANDARD_SIZE
                        "," G_FILE_ATTRIBUTE_STANDARD_DISPLAY_NAME,
                        G_FILE_QUERY_INFO_NONE, nullptr, &error);
  if (info == nullptr) return Fail(call, "unreadable", error);
  g_autoptr(GBytes) data = Read(file, info, call);
  if (data == nullptr) return;
  g_autoptr(FlValue) value = fl_value_new_map();
  // The other name of a file may not be text.
  fl_value_set_string_take(
      value, "name",
      fl_value_new_string(g_file_info_get_display_name(info)));
  fl_value_set_string_take(value, "data",
                           fl_value_new_uint8_list_from_bytes(data));
  Succeed(call, value);
}

void OnChosen(GtkFileChooserNative* dialog, gint response, FlMethodCall* held) {
  g_autoptr(GtkFileChooserNative) owned_dialog = dialog;
  g_autoptr(FlMethodCall) call = held;
  bool saved = false;
  if (response == GTK_RESPONSE_ACCEPT) {
    FlValue* data =
        fl_value_lookup_string(fl_method_call_get_args(call), "data");
    g_autoptr(GFile) file = gtk_file_chooser_get_file(GTK_FILE_CHOOSER(dialog));
    g_autoptr(GError) error = nullptr;
    saved = g_file_replace_contents(
        file, reinterpret_cast<const char*>(fl_value_get_uint8_list(data)),
        fl_value_get_length(data), nullptr, FALSE, G_FILE_CREATE_PRIVATE,
        nullptr, nullptr, &error);
    if (!saved) return Fail(call, "unwritable", error);
  }
  g_autoptr(FlValue) value = fl_value_new_bool(saved);
  Succeed(call, value);
}

std::string CopyPath() {
  return std::string(g_get_user_cache_dir()) + "/" APPLICATION_ID "/copy";
}

// It can be as large as all the chats, so the window must not wait for it.
void Copy(GFile* from, GFile* to, FlMethodCall* call) {
  g_file_copy_async(
      from, to,
      static_cast<GFileCopyFlags>(G_FILE_COPY_OVERWRITE |
                                  G_FILE_COPY_TARGET_DEFAULT_PERMS),
      G_PRIORITY_DEFAULT, nullptr, nullptr, nullptr,
      [](GObject* from, GAsyncResult* result, gpointer held) {
        g_autoptr(FlMethodCall) call = FL_METHOD_CALL(held);
        g_autoptr(GError) error = nullptr;
        if (!g_file_copy_finish(G_FILE(from), result, &error)) {
          return Fail(call, "unwritable", error);
        }
        g_autoptr(FlValue) value = fl_value_new_bool(true);
        Succeed(call, value);
      },
      g_object_ref(call));
}

void OnCopyDialog(GtkFileChooserNative* dialog, gint response,
                  FlMethodCall* held) {
  g_autoptr(GtkFileChooserNative) owned_dialog = dialog;
  g_autoptr(FlMethodCall) call = held;
  if (response != GTK_RESPONSE_ACCEPT) {
    g_autoptr(FlValue) value = fl_value_new_bool(false);
    return Succeed(call, value);
  }
  GtkFileChooser* chooser = GTK_FILE_CHOOSER(dialog);
  g_autoptr(GFile) chosen = gtk_file_chooser_get_file(chooser);
  g_autoptr(GFile) copy = g_file_new_for_path(CopyPath().c_str());
  const bool save =
      gtk_file_chooser_get_action(chooser) == GTK_FILE_CHOOSER_ACTION_SAVE;
  Copy(save ? copy : chosen, save ? chosen : copy, call);
}

}  // namespace

std::string NewCopy() {
  const std::string path = CopyPath();
  g_autofree gchar* folder = g_path_get_dirname(path.c_str());
  g_mkdir_with_parents(folder, 0700);
  g_remove(path.c_str());
  return path;
}

void SaveCopy(GtkWindow* window, FlMethodCall* call) {
  GtkFileChooserNative* dialog = gtk_file_chooser_native_new(
      nullptr, window, GTK_FILE_CHOOSER_ACTION_SAVE, nullptr, nullptr);
  GtkFileChooser* chooser = GTK_FILE_CHOOSER(dialog);
  gtk_file_chooser_set_current_name(
      chooser, fl_value_get_string(fl_method_call_get_args(call)));
  gtk_file_chooser_set_do_overwrite_confirmation(chooser, TRUE);
  Show(dialog, call, OnCopyDialog);
}

void PickCopy(GtkWindow* window, FlMethodCall* call) {
  Show(gtk_file_chooser_native_new(nullptr, window,
                                   GTK_FILE_CHOOSER_ACTION_OPEN, nullptr,
                                   nullptr),
       call, OnCopyDialog);
}

void Pick(GtkWindow* window, FlMethodCall* call) {
  GtkFileChooserNative* dialog = gtk_file_chooser_native_new(
      nullptr, window, GTK_FILE_CHOOSER_ACTION_OPEN, nullptr, nullptr);
  GtkFileFilter* filter = gtk_file_filter_new();
  gtk_file_filter_add_mime_type(filter, kImages);
  FlValue* video =
      fl_value_lookup_string(fl_method_call_get_args(call), "video");
  if (fl_value_get_bool(video)) {
    for (const char* type : kVideos) {
      gtk_file_filter_add_mime_type(filter, type);
    }
  }
  gtk_file_chooser_set_filter(GTK_FILE_CHOOSER(dialog), filter);
  Show(dialog, call, OnPicked);
}

void PickAny(GtkWindow* window, FlMethodCall* call) {
  Show(gtk_file_chooser_native_new(nullptr, window,
                                   GTK_FILE_CHOOSER_ACTION_OPEN, nullptr,
                                   nullptr),
       call, OnAnyPicked);
}

void SaveFile(GtkWindow* window, FlMethodCall* call) {
  GtkFileChooserNative* dialog = gtk_file_chooser_native_new(
      nullptr, window, GTK_FILE_CHOOSER_ACTION_SAVE, nullptr, nullptr);
  GtkFileChooser* chooser = GTK_FILE_CHOOSER(dialog);
  FlValue* name = fl_value_lookup_string(fl_method_call_get_args(call), "name");
  gtk_file_chooser_set_current_name(chooser, fl_value_get_string(name));
  gtk_file_chooser_set_do_overwrite_confirmation(chooser, TRUE);
  Show(dialog, call, OnChosen);
}
