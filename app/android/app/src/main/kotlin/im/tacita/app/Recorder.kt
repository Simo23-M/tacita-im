package im.tacita.app

import android.Manifest
import android.media.MediaRecorder
import android.os.Build
import android.os.Handler
import android.os.Looper
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodChannel
import java.io.IOException

/** Records voices. The other side is `lib/src/recorder.dart`. */
class Recorder(private val app: App, messenger: BinaryMessenger) {
    private val main = Handler(Looper.getMainLooper())
    private var recording: Recording? = null
    private val channel = MethodChannel(messenger, "im.tacita.app/recorder")

    init {
        channel.setMethodCallHandler { call, result ->
            when (call.method) {
                "start" -> start(result)
                "finish" -> {
                    main.removeCallbacksAndMessages(null)
                    app.activity?.stayOn(false)
                    result.success(recording?.finish())
                    recording = null
                }
                else -> result.notImplemented()
            }
        }
    }

    private fun start(result: MethodChannel.Result) {
        val activity = app.activity ?: return result.success(false)
        activity.askFor(Manifest.permission.RECORD_AUDIO) { allowed ->
            recording = if (allowed) Recording.start(app) else null
            if (recording != null) {
                // With the screen off Android silences the microphone.
                activity.stayOn(true)
                tellLevel()
            }
            result.success(recording != null)
        }
    }

    private fun tellLevel() {
        main.postDelayed({
            val level = recording?.level() ?: return@postDelayed
            channel.invokeMethod("level", level)
            tellLevel()
        }, INTERVAL)
    }

    private companion object {
        /** How often the level is told, in milliseconds: the same as in Dart. */
        const val INTERVAL = 100L
    }
}

private class Recording(private val recorder: MediaRecorder, private val file: HiddenFile) {
    /** From 0 to 1, the loudest since the last time. */
    fun level() = recorder.maxAmplitude / 32767.0

    /** Null if it was so short that there is nothing. */
    fun finish(): ByteArray? = file.use {
        try {
            recorder.stop()
            it.read()
        } catch (_: RuntimeException) {
            null
        } finally {
            recorder.release()
        }
    }

    companion object {
        fun start(app: App): Recording? {
            // Opus is better, and holds nothing hidden, but older phones cannot write it.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val opus = start(
                    app,
                    MediaRecorder.OutputFormat.OGG,
                    MediaRecorder.AudioEncoder.OPUS,
                    24_000,
                )
                if (opus != null) return opus
            }
            return start(
                app,
                MediaRecorder.OutputFormat.MPEG_4,
                MediaRecorder.AudioEncoder.AAC,
                48_000,
            )
        }

        private fun start(app: App, format: Int, encoder: Int, bitsPerSecond: Int): Recording? {
            val file = HiddenFile(app)
            @Suppress("DEPRECATION")
            val recorder = MediaRecorder()
            try {
                recorder.setAudioSource(MediaRecorder.AudioSource.MIC)
                recorder.setOutputFormat(format)
                recorder.setAudioEncoder(encoder)
                recorder.setAudioChannels(1)
                recorder.setAudioSamplingRate(48_000)
                recorder.setAudioEncodingBitRate(bitsPerSecond)
                recorder.setOutputFile(file.descriptor)
                recorder.prepare()
                recorder.start()
                return Recording(recorder, file)
            } catch (_: IOException) {
                // This phone cannot.
            } catch (_: RuntimeException) {
                // The same, or something else is using the microphone.
            }
            recorder.release()
            file.close()
            return null
        }
    }
}
