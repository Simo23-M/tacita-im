package im.tacita.app

import android.media.MediaMetadataRetriever
import android.media.MediaMetadataRetriever.METADATA_KEY_BITRATE
import android.media.MediaMetadataRetriever.METADATA_KEY_DURATION
import android.media.MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT
import android.media.MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH
import android.net.Uri
import androidx.annotation.OptIn
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.UnstableApi
import androidx.media3.effect.Presentation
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
    fun shrink(source: Uri, done: (ByteArray?) -> Unit) {
        val shape = measure(source) ?: return done(null)
        val file = HiddenFile(app)
        val quality = VideoEncoderSettings.Builder().setBitrate(shape.bitsPerSecond()).build()
        val encoders = DefaultEncoderFactory.Builder(app)
            .setRequestedVideoEncoderSettings(quality)
            .build()
        val smaller = if (shape.side > SIDE) {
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

    private fun measure(source: Uri): Shape? {
        val retriever = MediaMetadataRetriever()
        return try {
            retriever.setDataSource(app, source)
            fun read(key: Int) = retriever.extractMetadata(key)!!.toLong()
            Shape(
                side = minOf(read(METADATA_KEY_VIDEO_WIDTH), read(METADATA_KEY_VIDEO_HEIGHT)),
                seconds = read(METADATA_KEY_DURATION) / 1000 + 1,
                bitsPerSecond = read(METADATA_KEY_BITRATE),
            )
        } catch (_: RuntimeException) {
            null // Not a video, or not one that this phone can read.
        } finally {
            retriever.release()
        }
    }

    /** What a video is like. [side] is the shortest. */
    private class Shape(val side: Long, private val seconds: Long, private val bitsPerSecond: Long) {
        /** As good as possible, but that fits, and never more than it was. */
        fun bitsPerSecond(): Int {
            val fitting = LARGEST * 8 / seconds - SOUND
            return minOf(BEST, bitsPerSecond, fitting).coerceAtLeast(WORST).toInt()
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
