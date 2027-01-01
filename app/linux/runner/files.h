#ifndef RUNNER_FILES_H_
#define RUNNER_FILES_H_

#include <flutter_linux/flutter_linux.h>
#include <gtk/gtk.h>

#include <string>

// Files that the person chooses, read and written without copies elsewhere: a
// copy would stay on the disk without encryption. They answer `call` when the
// dialog closes.

// Answers with the content of a picture, or null. With `video` also of a video,
// already made smaller.
void Pick(GtkWindow* window, FlMethodCall* call);

// Answers with the name and the content of any file, or null.
void PickAny(GtkWindow* window, FlMethodCall* call);

// Writes `data` where the person chooses. Answers whether it was done. The
// arguments are `name`, which is only proposed, and `data`.
void SaveFile(GtkWindow* window, FlMethodCall* call);

// Where a copy of the chats is, encrypted by the core, on its way from or to
// where the person keeps it. Deletes the one that is there.
std::string NewCopy();

// Writes it where the person chooses, with a proposed name, or replaces it with
// the one that they choose. Both answer whether it was done.
void SaveCopy(GtkWindow* window, FlMethodCall* call);
void PickCopy(GtkWindow* window, FlMethodCall* call);

#endif  // RUNNER_FILES_H_
