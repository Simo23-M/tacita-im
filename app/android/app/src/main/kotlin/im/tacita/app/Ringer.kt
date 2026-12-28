package im.tacita.app

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.Ringtone
import android.media.RingtoneManager
import android.os.Build
import android.os.PowerManager
import android.os.VibrationEffect
import android.os.Vibrator

/**
 * Rings as the phone does for its own calls: with the ringtone that the person has chosen, and
 * only as much as they allow at that moment.
 */
class Ringer(private val context: Context) {
    private val attributes = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
        .build()
    private val vibrator = context.getSystemService(Vibrator::class.java)
    private val awake = context.getSystemService(PowerManager::class.java)
        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "tacita:ringing")
        .also { it.setReferenceCounted(false) }
    private var ringtone: Ringtone? = null

    fun start() {
        awake.acquire(LONGEST)
        val chosen = RingtoneManager.getActualDefaultRingtoneUri(context, RingtoneManager.TYPE_RINGTONE)
        // Null if the person has chosen silence.
        ringtone = chosen?.let { RingtoneManager.getRingtone(context, it) }?.also {
            it.audioAttributes = attributes
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) it.isLooping = true
            it.play()
        }
        val mode = context.getSystemService(AudioManager::class.java).ringerMode
        if (mode != AudioManager.RINGER_MODE_SILENT) vibrate()
    }

    fun stop() {
        ringtone?.stop()
        ringtone = null
        vibrator?.cancel()
        if (awake.isHeld) awake.release()
    }

    private fun vibrate() {
        val pattern = longArrayOf(0, 1000, 1000)
        // The same usage lets "do not disturb" stop it.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            vibrator?.vibrate(VibrationEffect.createWaveform(pattern, 0), attributes)
        } else {
            @Suppress("DEPRECATION")
            vibrator?.vibrate(pattern, 0, attributes)
        }
    }

    private companion object {
        /** More than a call ever rings. */
        const val LONGEST = 90_000L
    }
}
