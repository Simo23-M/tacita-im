package im.tacita.app

import android.graphics.Bitmap
import android.graphics.Rect
import android.os.Handler
import android.os.Looper
import android.util.Size
import android.view.Surface
import androidx.camera.core.CameraSelector
import androidx.camera.core.CameraState
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.core.content.ContextCompat
import io.flutter.view.TextureRegistry.SurfaceProducer
import java.util.concurrent.ExecutionException
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import kotlin.math.abs
import kotlin.math.max

/**
 * The camera during a call. What it sees is drawn on [screen], which this frees, and sent when
 * [NativeVideo.next] says so. Everything here is called from the main thread, except [draw].
 */
class CallCamera(
    private val activity: MainActivity,
    private val screen: SurfaceProducer,
    private val listener: Listener,
) {
    /** Called from the main thread. */
    interface Listener {
        /** The camera sees something, or has been turned. */
        fun onSize(width: Int, height: Int)

        /** It has stopped working. */
        fun onBroken()
    }

    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor()
    private var cameras: ProcessCameraProvider? = null
    private var open = true

    private val pictures = ImageAnalysis.Builder()
        .setResolutionSelector(
            ResolutionSelector.Builder().setResolutionStrategy(
                ResolutionStrategy(
                    Size(LONGEST, LONGEST * 3 / 4),
                    ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER,
                ),
            ).build(),
        )
        .setOutputImageFormat(ImageAnalysis.OUTPUT_IMAGE_FORMAT_RGBA_8888)
        // Already straight, however the phone is held.
        .setOutputImageRotationEnabled(true)
        .build()

    /** Where to draw pictures of this size. Null until the main thread has prepared it. */
    @Volatile
    private var surface: Pair<Size, Surface>? = null

    // Only for the worker.
    private var asked: Size? = null
    private var encoder: VideoEncoder? = null

    /** Calls [done] once, with whether it could. The permission must be there. */
    fun open(front: Boolean, done: (Boolean) -> Unit) {
        val waiting = ProcessCameraProvider.getInstance(activity)
        waiting.addListener({
            if (!open) return@addListener done(false)
            try {
                start(waiting.get(), front)
                done(true)
            } catch (_: ExecutionException) {
                done(false) // The cameras of this phone do not answer.
            } catch (_: IllegalArgumentException) {
                done(false) // There is none.
            } catch (_: IllegalStateException) {
                done(false) // The window is closing, or the camera has no such pictures.
            }
        }, ContextCompat.getMainExecutor(activity))
    }

    private fun start(cameras: ProcessCameraProvider, front: Boolean) {
        val order = listOf(CameraSelector.DEFAULT_FRONT_CAMERA, CameraSelector.DEFAULT_BACK_CAMERA)
            .let { if (front) it else it.reversed() }
        // Some have only one.
        val chosen = order.firstOrNull(cameras::hasCamera) ?: throw IllegalArgumentException()
        this.cameras = cameras
        pictures.setAnalyzer(worker) { it.use(::draw) }
        val camera = cameras.bindToLifecycle(activity, chosen, pictures)
        camera.cameraInfo.cameraState.observe(activity) {
            // The others go away by themselves.
            val serious = it.error?.type == CameraState.ErrorType.CRITICAL
            if (open && serious) listener.onBroken()
        }
    }

    fun close() {
        if (!open) return
        open = false
        pictures.clearAnalyzer()
        cameras?.unbind(pictures)
        worker.execute { encoder?.close() }
        worker.shutdown()
        // It is drawing at most one picture.
        worker.awaitTermination(1, TimeUnit.SECONDS)
        screen.release()
    }

    private fun draw(image: ImageProxy) {
        @Suppress("DEPRECATION")
        val rotation = activity.windowManager.defaultDisplay.rotation
        if (rotation != pictures.targetRotation) {
            main.post { pictures.targetRotation = rotation }
        }
        val picture = image.toBitmap()
        val size = Size(picture.width, picture.height)
        if (asked != size) {
            asked = size
            main.post { prepare(size) }
        }
        surface?.takeIf { it.first == size }?.let { drawOn(it.second, picture, size) }
        send(picture)
        picture.recycle()
    }

    private fun prepare(size: Size) {
        if (!open) return
        screen.setSize(size.width, size.height)
        surface = size to screen.surface
        listener.onSize(size.width, size.height)
    }

    private fun send(picture: Bitmap) {
        val order = NativeVideo.next()
        if (order == 0L) return
        val wish = abs(order)
        val rate = (wish and 0xffffffff).toInt()
        val size = sizeToSend(picture.width, picture.height, (wish shr 32).toInt())
        val last = encoder
        val encoder = if (last?.size == size && !last.broken) last else {
            last?.close()
            VideoEncoder.open(size, rate).also { encoder = it }
        }
        if (encoder != null) {
            encoder.prepare(rate, alone = order < 0)
            drawOn(encoder.surface, picture, size)
        }
    }

    companion object {
        /** The longest side of what the camera gives, in pixels. */
        const val LONGEST = 640

        private fun drawOn(surface: Surface, picture: Bitmap, size: Size) {
            try {
                val canvas = surface.lockHardwareCanvas()
                canvas.drawBitmap(picture, null, Rect(0, 0, size.width, size.height), null)
                surface.unlockCanvasAndPost(canvas)
            } catch (_: IllegalStateException) {
                // Whoever reads it has just closed.
            } catch (_: IllegalArgumentException) {
                // The same.
            }
        }

        /** Not larger than [longest], and as encoders like it: made of squares of 16 pixels. */
        fun sizeToSend(width: Int, height: Int, longest: Int): Size {
            val scale = minOf(1f, longest.toFloat() / max(width, height))
            val fit = { side: Int -> max(16, (side * scale / 16).toInt() * 16) }
            return Size(fit(width), fit(height))
        }
    }
}
