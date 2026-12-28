package im.tacita.app

import android.media.MediaFormat
import android.net.Uri
import androidx.annotation.OptIn
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.UnstableApi
import androidx.media3.effect.Presentation
import androidx.media3.inspector.MediaExtractorCompat
import androidx.media3.transformer.Composition
import androidx.media3.transformer.DefaultEncoderFactory
import androidx.media3.transformer.EditedMediaItem
import androidx.media3.transformer.Effects
import androidx.media3.transformer.ExportException
import androidx.media3.transformer.ExportResult
import androidx.media3.transformer.Transformer
import androidx.media3.transformer.VideoEncoderSettings
import java.io.IOException

/**
 * Makes videos small enough to be sent: a phone writes in half a minute as much as Tacita can
 * send. It also makes them all alike, so that every device can play them.
 */
@OptIn(UnstableApi::class)
class Shrinker(private val app: App) {
    /** Calls [done] with the new video, or null if it cannot be read. */
    fun shrink(source: Uri, shape: Shape, done: (ByteArray?) -> Unit) {
        val file = HiddenFile(app)
        val quality = VideoEncoderSettings.Builder().setBitrate(shape.bitsPerSecond()).build()
        val encoders = DefaultEncoderFactory.Builder(app)
            .setRequestedVideoEncoderSettings(quality)
            .build()
        val smaller = if (shape.side == null || shape.side > SIDE) {
            listOf(Presentation.createForShortSide(SIDE))
        } else {
            emptyList()
        }
        val video = EditedMediaItem.Builder(MediaItem.fromUri(source))
            .setEffects(Effects(emptyList(), smaller))
            .build()
        Transformer.Builder(app)
            .setVideoMimeType(MimeTypes.VIDEO_H264)
            .setAudioMimeType(MimeTypes.AUDIO_AAC)
            .setEncoderFactory(encoders)
            .addListener(object : Transformer.Listener {
                override fun onCompleted(composition: Composition, result: ExportResult) =
                    done(file.use(::readFrom))

                override fun onError(
                    composition: Composition,
                    result: ExportResult,
                    exception: ExportException,
                ) {
                    file.close()
                    done(null)
                }
            })
            .build()
            .start(video, file.path)
    }

    private fun readFrom(file: HiddenFile) = try {
        file.read()
    } catch (_: IOException) {
        null
    }

    /**
     * What a video is like, or null if it is not one. It takes a while, so not on the thread of
     * the screen.
     *
     * The readers are those that [Transformer] uses: Android's know fewer kinds of files.
     */
    fun measure(source: Uri): Shape? {
        val extractor = MediaExtractorCompat(app)
        return try {
            extractor.setDataSource(source, 0)
            val formats = (0 until extractor.trackCount).map(extractor::getTrackFormat)
            val video = formats.firstOrNull {
                it.getString(MediaFormat.KEY_MIME)?.startsWith("video/") == true
            }
            video?.let { Shape(it.side(), it.seconds(), bytes(source)) }
        } catch (_: IOException) {
            null
        } catch (_: RuntimeException) {
            null // Damaged, or the app that showed the list gave no access to it.
        } finally {
            extractor.release()
        }
    }

    private fun MediaFormat.side(): Int? =
        if (containsKey(MediaFormat.KEY_WIDTH) && containsKey(MediaFormat.KEY_HEIGHT)) {
            minOf(getInteger(MediaFormat.KEY_WIDTH), getInteger(MediaFormat.KEY_HEIGHT))
        } else {
            null
        }

    private fun MediaFormat.seconds(): Long? =
        if (containsKey(MediaFormat.KEY_DURATION)) {
            (getLong(MediaFormat.KEY_DURATION) / 1_000_000 + 1).takeIf { it > 0 }
        } else {
            null
        }

    private fun bytes(source: Uri): Long? =
        app.contentResolver.openAssetFileDescriptor(source, "r")?.use { it.length }
            ?.takeIf { it > 0 }

    /** What a video is like. [side] is the shortest. Some files do not say everything. */
    class Shape(val side: Int?, private val seconds: Long?, private val bytes: Long?) {
        /** As good as possible, but that fits, and never more than it was. */
        fun bitsPerSecond(): Int {
            if (seconds == null) return BEST.toInt()
            val before = if (bytes == null) BEST else bytes * 8 / seconds
            val fitting = LARGEST * 8 / seconds - SOUND
            return minOf(BEST, before, fitting).coerceAtLeast(WORST).toInt()
        }
    }

    private companion object {
        /** The shortest side, in pixels. */
        const val SIDE = 720

        /** A little less than what Tacita can send, because encoders are not exact. */
        const val LARGEST = 56L * 1024 * 1024

        /** Bits per second. */
        const val SOUND = 200_000L
        const val BEST = 2_500_000L
        const val WORST = 400_000L
    }
}
