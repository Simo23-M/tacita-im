package im.tacita.app

import android.graphics.Bitmap
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaDataSource
import android.media.MediaMetadataRetriever
import android.media.MediaMetadataRetriever.METADATA_KEY_DURATION
import android.media.MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION
import android.media.MediaPlayer
import android.os.Build
import android.os.Handler
import android.os.Looper
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.view.TextureRegistry.SurfaceProducer
import java.io.IOException
import java.nio.ByteBuffer
import java.util.concurrent.Executors

/** Plays voices and videos, from memory. The other side is `lib/src/player.dart`. */
class Player(private val app: App, private val engine: FlutterEngine) {
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor()
    private var player: MediaPlayer? = null
    private var screen: SurfaceProducer? = null
    private var focus: AudioFocusRequest? = null
    private val channel = MethodChannel(engine.dartExecutor.binaryMessenger, "im.tacita.app/player")

    init {
        channel.setMethodCallHandler(::handle)
    }

    private fun handle(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "play" -> play(call.arguments()!!, result)
            "probe" -> worker.execute {
                val found = probe(call.arguments()!!)
                main.post { answer(result, found) }
            }
            "pause" -> {
                player?.pause()
                if (screen != null) app.activity?.stayOn(false)
                result.success(null)
            }
            "resume" -> {
                resume()
                result.success(null)
            }
            "seek" -> {
                seek(call.arguments()!!)
                result.success(null)
            }
            "stop" -> {
                stop()
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }

    private fun answer(result: MethodChannel.Result, value: Any?) {
        if (value != null) result.success(value) else result.error("unreadable", null, null)
    }

    private fun play(data: ByteArray, result: MethodChannel.Result) {
        stop()
        val player = MediaPlayer()
        this.player = player
        // Exactly one answer, whatever happens and in whatever order.
        var waiting: MethodChannel.Result? = result
        fun answerOnce(value: Any?) {
            waiting?.let { answer(it, value) }
            waiting = null
        }
        player.setOnErrorListener { _, _, _ ->
            if (waiting != null) answerOnce(null) else channel.invokeMethod("ended", null)
            true
        }
        player.setOnCompletionListener { channel.invokeMethod("ended", null) }
        player.setOnPreparedListener {
            // Another one may have taken its place.
            if (this.player != player) return@setOnPreparedListener answerOnce(null)
            val opened = mutableMapOf("duration" to player.duration)
            if (player.videoWidth > 0) {
                val screen = show(player)
                opened["texture"] = screen.id().toInt()
                opened["turns"] = if (screen.handlesCropAndRotation()) 0 else turns(data)
            }
            resume()
            tellPosition()
            answerOnce(opened)
        }
        try {
            player.setAudioAttributes(SPEECH)
            player.setDataSource(Bytes(data))
            player.prepareAsync()
        } catch (_: IOException) {
            answerOnce(null)
        }
    }

    /** Draws on something that Flutter can show, and that Android can take away. */
    private fun show(player: MediaPlayer): SurfaceProducer {
        val screen = engine.renderer.createSurfaceProducer()
        this.screen = screen
        screen.setSize(player.videoWidth, player.videoHeight)
        screen.setCallback(object : SurfaceProducer.Callback {
            override fun onSurfaceAvailable() = player.setSurface(screen.surface)

            override fun onSurfaceCleanup() = player.setSurface(null)
        })
        player.setSurface(screen.surface)
        return screen
    }

    private fun resume() {
        val player = player ?: return
        takeFocus()
        player.start()
        if (screen != null) app.activity?.stayOn(true)
    }

    private fun seek(position: Int) {
        // Otherwise a video only stops at some of its moments, seconds apart.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            player?.seekTo(position.toLong(), MediaPlayer.SEEK_CLOSEST)
        } else {
            player?.seekTo(position)
        }
    }

    private fun stop() {
        main.removeCallbacksAndMessages(null)
        player?.release()
        player = null
        // Not during a call, which may need it on.
        if (screen != null) app.activity?.stayOn(false)
        screen?.release()
        screen = null
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            focus?.let(audio::abandonAudioFocusRequest)
            focus = null
        }
    }

    private fun tellPosition() {
        main.postDelayed({
            val player = player ?: return@postDelayed
            if (player.isPlaying) channel.invokeMethod("position", player.currentPosition)
            tellPosition()
        }, INTERVAL)
    }

    /** Asks music to wait. */
    private fun takeFocus() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O || focus != null) return
        focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
            .setAudioAttributes(SPEECH)
            .build()
            .also(audio::requestAudioFocus)
    }

    private val audio get() = app.getSystemService(AudioManager::class.java)

    /** One moment of a video, already straight, and how long it lasts. Null if unreadable. */
    private fun probe(data: ByteArray): Map<String, Any>? = read(data) { video ->
        val duration = video.extractMetadata(METADATA_KEY_DURATION)?.toInt() ?: return@read null
        val moment = video.getFrameAtTime(0)?.let {
            if (it.config == Bitmap.Config.ARGB_8888) it else it.copy(Bitmap.Config.ARGB_8888, false)
        } ?: return@read null
        val pixels = ByteBuffer.allocate(moment.byteCount)
        moment.copyPixelsToBuffer(pixels)
        mapOf(
            "duration" to duration,
            "width" to moment.width,
            "height" to moment.height,
            "pixels" to pixels.array(),
        )
    }

    private fun turns(data: ByteArray) = read(data) {
        it.extractMetadata(METADATA_KEY_VIDEO_ROTATION)?.toInt()?.div(90)
    } ?: 0

    private fun <T> read(data: ByteArray, job: (MediaMetadataRetriever) -> T?): T? {
        val retriever = MediaMetadataRetriever()
        return try {
            retriever.setDataSource(Bytes(data))
            job(retriever)
        } catch (_: RuntimeException) {
            null // Its way to say that it cannot read it.
        } finally {
            retriever.release()
        }
    }

    private class Bytes(private val data: ByteArray) : MediaDataSource() {
        override fun getSize() = data.size.toLong()

        override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
            if (position < 0 || position >= data.size) return -1
            val start = position.toInt()
            val length = minOf(size, data.size - start)
            data.copyInto(buffer, offset, start, start + length)
            return length
        }

        override fun close() = Unit
    }

    private companion object {
        /** How often the position is told, in milliseconds. */
        const val INTERVAL = 100L

        val SPEECH: AudioAttributes = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
            .build()
    }
}
