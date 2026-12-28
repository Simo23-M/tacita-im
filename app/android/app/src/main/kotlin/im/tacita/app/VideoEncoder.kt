package im.tacita.app

import android.media.MediaCodec
import android.media.MediaCodecInfo.CodecCapabilities
import android.media.MediaCodecInfo.EncoderCapabilities
import android.media.MediaFormat
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.util.Size
import android.view.Surface
import java.io.IOException
import kotlin.math.abs

/** Turns what is drawn on [surface] into VP8, and sends it. */
class VideoEncoder private constructor(private val codec: MediaCodec, val size: Size) {
    private val thread = HandlerThread("call encoder").also { it.start() }
    lateinit var surface: Surface
        private set
    private var rate = 0

    /** It cannot be used any more. */
    @Volatile
    var broken = false
        private set

    private fun start(rate: Int) {
        this.rate = rate
        codec.setCallback(object : MediaCodec.Callback() {
            override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
                try {
                    val buffer = codec.getOutputBuffer(index)
                    if (buffer != null && info.size > 0) {
                        val picture = ByteArray(info.size)
                        buffer.position(info.offset)
                        buffer.get(picture)
                        NativeVideo.show(picture)
                    }
                    codec.releaseOutputBuffer(index, false)
                } catch (_: IllegalStateException) {
                    broken = true
                }
            }

            override fun onError(codec: MediaCodec, error: MediaCodec.CodecException) {
                broken = true
            }

            // The surface takes its place.
            override fun onInputBufferAvailable(codec: MediaCodec, index: Int) = Unit

            override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) = Unit
        }, Handler(thread.looper))
        val format = MediaFormat.createVideoFormat(TYPE, size.width, size.height)
        format.setInteger(MediaFormat.KEY_COLOR_FORMAT, CodecCapabilities.COLOR_FormatSurface)
        format.setInteger(MediaFormat.KEY_BIT_RATE, rate)
        format.setInteger(MediaFormat.KEY_FRAME_RATE, 20)
        // Pictures that stand alone are made when someone asks.
        format.setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 60 * 60)
        val steady = EncoderCapabilities.BITRATE_MODE_CBR
        val abilities = codec.codecInfo.getCapabilitiesForType(TYPE).encoderCapabilities
        if (abilities.isBitrateModeSupported(steady)) {
            format.setInteger(MediaFormat.KEY_BITRATE_MODE, steady)
        }
        codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        surface = codec.createInputSurface()
        codec.start()
    }

    /** Follows an order of [NativeVideo.next] for the picture that is about to be drawn. */
    fun prepare(order: Int) {
        val changes = Bundle()
        if (abs(order) != rate) {
            rate = abs(order)
            changes.putInt(MediaCodec.PARAMETER_KEY_VIDEO_BITRATE, rate)
        }
        if (order < 0) changes.putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
        if (changes.isEmpty) return
        try {
            codec.setParameters(changes)
        } catch (_: IllegalStateException) {
            broken = true
        }
    }

    fun close() {
        codec.release()
        if (::surface.isInitialized) surface.release()
        thread.quitSafely()
    }

    companion object {
        const val TYPE = MediaFormat.MIMETYPE_VIDEO_VP8

        /** Null if this phone cannot do it now. */
        fun open(size: Size, rate: Int): VideoEncoder? {
            val codec = try {
                MediaCodec.createEncoderByType(TYPE)
            } catch (_: IOException) {
                return null
            } catch (_: IllegalArgumentException) {
                return null
            }
            val encoder = VideoEncoder(codec, size)
            return try {
                encoder.also { it.start(rate) }
            } catch (_: RuntimeException) {
                // All its ways to refuse a format, or to be busy.
                encoder.close()
                null
            }
        }
    }
}
