package im.tacita.app

import android.media.MediaCodec
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.Surface
import io.flutter.view.TextureRegistry.SurfaceProducer
import java.io.IOException
import java.util.concurrent.ExecutionException
import java.util.concurrent.FutureTask
import kotlin.concurrent.thread

/**
 * Draws on [screen], which this frees, what the camera of a person sees. Pictures are
 * decoded by Android in a process of its own, where a malicious one can do little.
 */
class CallView(
    private val lane: Int,
    private val screen: SurfaceProducer,
    /** Called from the main thread when the pictures have a new width and height. */
    private val onSize: (Int, Int) -> Unit,
) {
    private val main = Handler(Looper.getMainLooper())

    @Volatile
    private var open = true
    private var codec: MediaCodec? = null
    private val info = MediaCodec.BufferInfo()
    private val drawing = thread(name = "call pictures") { drawAll() }

    /** From the main thread. */
    fun close() {
        open = false
        // It may be waiting for this thread.
        drawing.interrupt()
        drawing.join()
        screen.release()
    }

    private fun drawAll() {
        val last = IntArray(2)
        val size = IntArray(2)
        try {
            while (open) {
                val picture = NativeVideo.take(lane, size)
                if (picture != null) {
                    val alone = size[0] > 0
                    if (alone && (codec == null || !size.contentEquals(last))) {
                        release()
                        codec = start(size[0], size[1])
                        size.copyInto(last)
                    }
                    if (codec != null && !decode(picture)) {
                        release()
                        NativeVideo.startAgain(lane)
                    }
                }
                draw(0)
            }
        } catch (_: InterruptedException) {
            // Closed.
        }
        release()
    }

    private fun start(width: Int, height: Int): MediaCodec? {
        val surface = prepare(width, height)
        val codec = try {
            MediaCodec.createDecoderByType(VideoEncoder.TYPE)
        } catch (_: IOException) {
            return null
        } catch (_: IllegalArgumentException) {
            return null
        }
        val format = MediaFormat.createVideoFormat(VideoEncoder.TYPE, width, height)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
        }
        return try {
            codec.configure(format, surface, null, 0)
            codec.start()
            codec
        } catch (_: RuntimeException) {
            // All its ways to refuse a format, or to be busy.
            codec.release()
            null
        }
    }

    /** The screen belongs to the main thread. */
    private fun prepare(width: Int, height: Int): Surface? {
        val task = FutureTask {
            if (!open) return@FutureTask null
            screen.setSize(width, height)
            onSize(width, height)
            screen.surface
        }
        main.post(task)
        return try {
            task.get()
        } catch (_: ExecutionException) {
            null
        }
    }

    /** Whether the decoder has taken it. */
    private fun decode(picture: ByteArray): Boolean {
        val codec = codec ?: return false
        return try {
            val index = codec.dequeueInputBuffer(PATIENCE)
            if (index < 0) return false
            val buffer = codec.getInputBuffer(index) ?: return false
            if (buffer.capacity() < picture.size) return false
            buffer.clear()
            buffer.put(picture)
            codec.queueInputBuffer(index, 0, picture.size, System.nanoTime() / 1000, 0)
            draw(SOON)
        } catch (_: IllegalStateException) {
            false
        }
    }

    /** Shows what is ready within [wait] microseconds. False if the decoder is broken. */
    private fun draw(wait: Long): Boolean {
        val codec = codec ?: return true
        try {
            var index = codec.dequeueOutputBuffer(info, wait)
            while (index != MediaCodec.INFO_TRY_AGAIN_LATER) {
                if (index >= 0) codec.releaseOutputBuffer(index, true)
                index = codec.dequeueOutputBuffer(info, 0)
            }
            return true
        } catch (_: IllegalStateException) {
            return false
        }
    }

    private fun release() {
        codec?.release()
        codec = null
    }

    private companion object {
        // In microseconds. A decoder that is so late has stopped.
        const val PATIENCE = 500_000L

        /** Most pictures are ready by then. */
        const val SOON = 10_000L
    }
}
