#include "files.h"

#include <initializer_list>

namespace {

// Larger ones cannot be sent. A photo is made smaller first.
constexpr goffset kLargest = 256 * 1024 * 1024;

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

void OnPicked(GtkFileChooserNative* dialog, gint response, FlMethodCall* held) {
  g_autoptr(GtkFileChooserNative) owned_dialog = dialog;
  g_autoptr(FlMethodCall) call = held;
  if (response != GTK_RESPONSE_ACCEPT) return Succeed(call, nullptr);
  g_autoptr(GFile) file = gtk_file_chooser_get_file(GTK_FILE_CHOOSER(dialog));
  g_autoptr(GError) error = nullptr;
  g_autoptr(GFileInfo) info =
      g_file_query_info(file, G_FILE_ATTRIBUTE_STANDARD_SIZE,
                        G_FILE_QUERY_INFO_NONE, nullptr, &error);
  if (info == nullptr) return Fail(call, "unreadable", error);
  if (g_file_info_get_size(info) > kLargest) {
    return Fail(call, "too-large", nullptr);
  }
  g_autoptr(GBytes) data = g_file_load_bytes(file, nullptr, nullptr, &error);
  if (data == nullptr) return Fail(call, "unreadable", error);
  g_autoptr(FlValue) value = fl_value_new_uint8_list_from_bytes(data);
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

}  // namespace

void Pick(GtkWindow* window, FlMethodCall* call) {
  GtkFileChooserNative* dialog = gtk_file_chooser_native_new(
      nullptr, window, GTK_FILE_CHOOSER_ACTION_OPEN, nullptr, nullptr);
  GtkFileFilter* filter = gtk_file_filter_new();
  for (const char* type :
       {"image/jpeg", "image/png", "image/gif", "image/webp"}) {
    gtk_file_filter_add_mime_type(filter, type);
  }
  FlValue* video =
      fl_value_lookup_string(fl_method_call_get_args(call), "video");
  if (fl_value_get_bool(video)) {
    gtk_file_filter_add_mime_type(filter, "video/mp4");
    gtk_file_filter_add_mime_type(filter, "video/quicktime");
  }
  gtk_file_chooser_set_filter(GTK_FILE_CHOOSER(dialog), filter);
  Show(dialog, call, OnPicked);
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
