package im.tacita.app

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.provider.OpenableColumns
import io.flutter.plugin.common.MethodChannel
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.util.concurrent.Executors

/**
 * Files that the person chooses, read and written without copies elsewhere: a copy would stay on
 * the phone without encryption. Android shows the lists, so Tacita needs no permission and sees
 * only what is chosen.
 */
class Files(private val app: App) {
    private val shrinker = Shrinker(app)
    private val worker = Executors.newSingleThreadExecutor()
    private val main = Handler(Looper.getMainLooper())

    /**
     * Answers with the content of a picture, or null. With [video] also of a video, already made
     * smaller.
     */
    fun pick(video: Boolean, result: MethodChannel.Result) {
        val pick = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            Intent(MediaStore.ACTION_PICK_IMAGES)
        } else {
            Intent(Intent.ACTION_GET_CONTENT).addCategory(Intent.CATEGORY_OPENABLE)
        }
        if (video) {
            pick.setType("*/*").putExtra(Intent.EXTRA_MIME_TYPES, arrayOf("image/*", "video/*"))
        } else {
            pick.setType("image/*")
        }
        choose(pick, result) { chosen ->
            if (chosen == null) return@choose result.success(null)
            val type = app.contentResolver.getType(chosen).orEmpty()
            if (type.startsWith("image/")) return@choose readPicture(chosen, result)
            worker.execute {
                val shape = shrinker.measure(chosen)
                main.post {
                    when {
                        shape != null -> shrinker.shrink(chosen, shape) {
                            if (it == null) badVideo(result) else result.success(it)
                        }
                        type.startsWith("video/") -> badVideo(result)
                        // Some apps do not know what they have.
                        else -> readPicture(chosen, result)
                    }
                }
            }
        }
    }

    /** Answers with the name and the content of any file, or null. */
    fun pickAny(result: MethodChannel.Result) {
        val pick = Intent(Intent.ACTION_OPEN_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("*/*")
        choose(pick, result) { chosen ->
            if (chosen == null) return@choose result.success(null)
            work(result, "unreadable") {
                mapOf("name" to nameOf(chosen), "data" to read(chosen))
            }
        }
    }

    private fun nameOf(chosen: Uri): String {
        val name = arrayOf(OpenableColumns.DISPLAY_NAME)
        return app.contentResolver.query(chosen, name, null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }.orEmpty()
    }

    private fun badVideo(result: MethodChannel.Result) = result.error("bad-video", null, null)

    private fun readPicture(chosen: Uri, result: MethodChannel.Result) =
        work(result, "unreadable") { read(chosen) }

    /** Writes [data] where the person chooses, and answers whether it was done. */
    fun save(name: String, type: String, data: ByteArray, result: MethodChannel.Result) {
        val create = Intent(Intent.ACTION_CREATE_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType(type)
            .putExtra(Intent.EXTRA_TITLE, name)
        choose(create, result) { chosen ->
            if (chosen == null) return@choose result.success(false)
            work(result, "unwritable") {
                val output = app.contentResolver.openOutputStream(chosen, "wt")
                (output ?: throw IOException()).use { it.write(data) }
                true
            }
        }
    }

    /**
     * A copy of the chats, encrypted by the core, on its way from or to where the person keeps
     * it. The system does not include it in its own copies.
     */
    private val copy get() = File(app.noBackupFilesDir, "copy")

    /** Its place, where nothing is left. */
    fun newCopy(): File = copy.apply { delete() }

    fun saveCopy(name: String, result: MethodChannel.Result) {
        val create = Intent(Intent.ACTION_CREATE_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("application/octet-stream")
            .putExtra(Intent.EXTRA_TITLE, name)
        choose(create, result) { chosen ->
            if (chosen == null) return@choose result.success(false)
            work(result, "unwritable") {
                val output = app.contentResolver.openOutputStream(chosen, "wt")
                (output ?: throw IOException()).use { to ->
                    copy.inputStream().use { it.copyTo(to) }
                }
                true
            }
        }
    }

    fun pickCopy(result: MethodChannel.Result) {
        val pick = Intent(Intent.ACTION_OPEN_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("*/*")
        choose(pick, result) { chosen ->
            if (chosen == null) return@choose result.success(false)
            work(result, "unwritable") {
                val input = app.contentResolver.openInputStream(chosen) ?: throw IOException()
                input.use { from -> copy.outputStream().use { from.copyTo(it) } }
                true
            }
        }
    }

    private fun choose(intent: Intent, result: MethodChannel.Result, done: (Uri?) -> Unit) {
        val activity = app.activity ?: return result.success(null)
        activity.choose(intent, done)
    }

    /** Runs [job] away from the screen, which would freeze, and answers with what it gives. */
    private fun work(result: MethodChannel.Result, failure: String, job: () -> Any) {
        worker.execute {
            val (value, problem) = try {
                job() to null
            } catch (_: TooLarge) {
                null to "too-large"
            } catch (_: IOException) {
                null to failure
            } catch (_: SecurityException) {
                // The app that showed the list gave no access to the choice.
                null to failure
            }
            main.post {
                if (problem == null) result.success(value) else result.error(problem, null, null)
            }
        }
    }

    private fun read(chosen: Uri): ByteArray {
        val input = app.contentResolver.openInputStream(chosen) ?: throw IOException()
        return input.use {
            val data = ByteArrayOutputStream()
            val buffer = ByteArray(64 * 1024)
            while (true) {
                val length = it.read(buffer)
                if (length < 0) break
                if (data.size() + length > LARGEST) throw TooLarge()
                data.write(buffer, 0, length)
            }
            data.toByteArray()
        }
    }

    private class TooLarge : Exception()

    private companion object {
        /** Larger ones cannot be sent. A photo is made smaller first. */
        const val LARGEST = 40 * 1024 * 1024
    }
}
