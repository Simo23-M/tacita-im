package im.tacita.app

import android.content.Context
import android.os.ParcelFileDescriptor
import java.io.Closeable
import java.io.File
import java.io.FileDescriptor
import java.io.FileInputStream
import java.io.IOException

/**
 * Where to write what Android can only write to a file. It has no name from the start, so
 * nothing else can open it, and it disappears when it is closed, or if the app dies.
 */
class HiddenFile(context: Context) : Closeable {
    private val file: ParcelFileDescriptor

    init {
        val named = File.createTempFile("hidden", null, context.cacheDir)
        file = try {
            ParcelFileDescriptor.open(named, ParcelFileDescriptor.MODE_READ_WRITE)
        } finally {
            named.delete()
        }
    }

    val descriptor: FileDescriptor get() = file.fileDescriptor

    /** For what only takes a path. It works in this process alone. */
    val path get() = "/proc/self/fd/${file.fd}"

    /** All that was written. */
    fun read(): ByteArray {
        val input = FileInputStream(descriptor)
        input.channel.position(0)
        if (file.statSize > Int.MAX_VALUE) throw IOException()
        return input.readBytes()
    }

    override fun close() = file.close()
}
