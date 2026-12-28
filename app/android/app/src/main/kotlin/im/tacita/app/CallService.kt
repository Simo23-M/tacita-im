package im.tacita.app

import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.PowerManager
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat

/**
 * Lets a call go on without a window. Without it Android would silence the microphone, and
 * then stop the app.
 */
class CallService : Service() {
    private lateinit var awake: PowerManager.WakeLock

    override fun onBind(intent: Intent?) = null

    override fun onCreate() {
        super.onCreate()
        awake = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "tacita:call")
        awake.acquire(LONGEST)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
        } else {
            0
        }
        val notification = Notices(this).call(intent?.getStringExtra(NAME).orEmpty())
        try {
            ServiceCompat.startForeground(this, CALL, notification, type)
        } catch (_: IllegalStateException) {
            // Android did not see a window. The call lasts as long as it lets it.
            stopSelf()
        } catch (_: SecurityException) {
            // The same, or the microphone has just been forbidden.
            stopSelf()
        }
        // The call would be lost anyway.
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        if (awake.isHeld) awake.release()
        super.onDestroy()
    }

    companion object {
        private const val CALL = 3
        private const val NAME = "name"

        /** As in [Calls]. */
        private const val LONGEST = 12 * 60 * 60 * 1000L

        fun start(context: Context, name: String) {
            val intent = Intent(context, CallService::class.java).putExtra(NAME, name)
            try {
                ContextCompat.startForegroundService(context, intent)
            } catch (_: IllegalStateException) {
                // As above.
            }
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, CallService::class.java))
        }
    }
}
