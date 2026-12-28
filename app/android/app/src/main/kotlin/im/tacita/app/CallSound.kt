package im.tacita.app

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.media.audiofx.AcousticEchoCanceler
import android.media.audiofx.NoiseSuppressor
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.Process
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

/** The speaker and the microphone of a call, from [play] until [close]. */
class CallSound(context: Context) {
    private val manager = context.getSystemService(AudioManager::class.java)
    private val attributes = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
        .build()
    private val open = AtomicBoolean(true)
    private var playing: Thread? = null
    private var recording: Thread? = null
    private var focus: AudioFocusRequest? = null

    /** Whether the voice comes out loud, instead of near the ear. */
    var loud = false
        set(value) {
            field = value
            route()
        }

    /** Whether the phone is far from the ear, because there is a video. */
    var watched = false
        set(value) {
            field = value
            route()
        }

    /** Headphones come and go during a call. */
    private val devices = object : AudioDeviceCallback() {
        override fun onAudioDevicesAdded(added: Array<AudioDeviceInfo>) = route()

        override fun onAudioDevicesRemoved(removed: Array<AudioDeviceInfo>) = route()
    }

    /** Opens the speaker. Other apps stop playing. */
    fun play() {
        if (playing != null) return
        manager.mode = AudioManager.MODE_IN_COMMUNICATION
        askForFocus()
        manager.registerAudioDeviceCallback(devices, Handler(Looper.getMainLooper()))
        route()
        playing = thread(name = "call speaker") { playAll() }
    }

    /** Opens the microphone, and tells whether it could. The permission must be there. */
    @SuppressLint("MissingPermission")
    fun record(): Boolean {
        if (recording != null) return true
        val least = AudioRecord.getMinBufferSize(
            NativeSound.RATE,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
        )
        if (least <= 0) return false
        val record = try {
            AudioRecord(
                // The one from which the system removes the echo.
                MediaRecorder.AudioSource.VOICE_COMMUNICATION,
                NativeSound.RATE,
                AudioFormat.CHANNEL_IN_MONO,
                AudioFormat.ENCODING_PCM_16BIT,
                maxOf(least, STEP * 2 * 8),
            )
        } catch (_: RuntimeException) {
            return false
        }
        if (record.state == AudioRecord.STATE_INITIALIZED) record.startRecording()
        if (record.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
            record.release()
            return false
        }
        // Some phones do not do it without being asked.
        val effects = listOfNotNull(
            AcousticEchoCanceler.create(record.audioSessionId),
            NoiseSuppressor.create(record.audioSessionId),
        )
        effects.forEach { it.enabled = true }
        recording = thread(name = "call microphone") {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val samples = ShortArray(STEP)
            while (open.get()) {
                val count = record.read(samples, 0, samples.size)
                if (count < 0) break
                NativeSound.record(samples, count)
            }
            effects.forEach { it.release() }
            record.release()
        }
        return true
    }

    fun close() {
        if (!open.getAndSet(false)) return
        // At most a few hundredths of a second.
        playing?.join()
        recording?.join()
        if (playing == null) return
        manager.unregisterAudioDeviceCallback(devices)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            manager.clearCommunicationDevice()
        } else {
            @Suppress("DEPRECATION")
            manager.isSpeakerphoneOn = false
        }
        manager.mode = AudioManager.MODE_NORMAL
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            focus?.let(manager::abandonAudioFocusRequest)
        } else {
            @Suppress("DEPRECATION")
            manager.abandonAudioFocus(null)
        }
    }

    private fun playAll() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
        val format = AudioFormat.Builder()
            .setSampleRate(NativeSound.RATE)
            .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
            .build()
        val least = AudioTrack.getMinBufferSize(
            NativeSound.RATE,
            AudioFormat.CHANNEL_OUT_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
        )
        val builder = AudioTrack.Builder()
            .setAudioAttributes(attributes)
            .setAudioFormat(format)
            .setBufferSizeInBytes(maxOf(least, STEP * 2 * 4))
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            builder.setPerformanceMode(AudioTrack.PERFORMANCE_MODE_LOW_LATENCY)
        }
        val track = try {
            builder.build()
        } catch (_: RuntimeException) {
            // No speaker. The other person can still hear this one.
            return
        }
        track.play()
        val samples = ShortArray(STEP)
        while (open.get()) {
            NativeSound.play(samples, samples.size)
            if (track.write(samples, 0, samples.size) < 0) break
        }
        track.release()
    }

    private fun askForFocus() {
        val gain = AudioManager.AUDIOFOCUS_GAIN_TRANSIENT
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            focus = AudioFocusRequest.Builder(gain).setAudioAttributes(attributes).build()
                .also(manager::requestAudioFocus)
        } else {
            @Suppress("DEPRECATION")
            manager.requestAudioFocus(null, AudioManager.STREAM_VOICE_CALL, gain)
        }
    }

    /** Chooses where the voice comes out. Headphones win over the ear, not over [loud]. */
    private fun route() {
        if (!open.get()) return
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            // Headphones with a cable are chosen by the system.
            @Suppress("DEPRECATION")
            manager.isSpeakerphoneOn = loud || (watched && !hasHeadphones())
            return
        }
        val order = when {
            loud -> listOf(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER)
            watched -> QUIET - AudioDeviceInfo.TYPE_BUILTIN_EARPIECE
            else -> QUIET
        }
        val available = manager.availableCommunicationDevices
        order.firstNotNullOfOrNull { type -> available.find { it.type == type } }
            ?.let(manager::setCommunicationDevice)
    }

    private fun hasHeadphones() = manager.getDevices(AudioManager.GET_DEVICES_OUTPUTS).any {
        it.type in QUIET &&
            it.type != AudioDeviceInfo.TYPE_BUILTIN_EARPIECE &&
            it.type != AudioDeviceInfo.TYPE_BUILTIN_SPEAKER
    }

    private companion object {
        /** 10 ms. */
        const val STEP = NativeSound.RATE / 100

        /** Where to be heard without disturbing others, the best first. */
        val QUIET = listOf(
            AudioDeviceInfo.TYPE_BLE_HEADSET,
            AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
            AudioDeviceInfo.TYPE_HEARING_AID,
            AudioDeviceInfo.TYPE_USB_HEADSET,
            AudioDeviceInfo.TYPE_WIRED_HEADSET,
            AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
            AudioDeviceInfo.TYPE_BUILTIN_EARPIECE,
            AudioDeviceInfo.TYPE_BUILTIN_SPEAKER,
        )
    }
}
