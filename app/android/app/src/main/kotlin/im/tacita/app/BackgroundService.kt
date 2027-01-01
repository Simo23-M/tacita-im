package im.tacita.app

import android.app.AlarmManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.core.content.edit

/**
 * Keeps the app running without a window, so that messages arrive from the relay
 * directly and no push service learns when. See ADR 0015.
 */
class BackgroundService : Service() {
    override fun onBind(intent: Intent?) = null

    override fun onCreate() {
        super.onCreate()
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
        } else {
            0
        }
        val notification = Notices(this).connection()
        try {
            ServiceCompat.startForeground(this, CONNECTION, notification, type)
        } catch (_: IllegalStateException) {
            // Android sometimes forbids it from the background. The next opening of the
            // app, or the next check, tries again.
            stopSelf()
            return
        }
        // Reading it starts it.
        (application as App).engine
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        scheduleCheck(this)
        return START_STICKY
    }

    companion object {
        private const val CONNECTION = 1
        private const val ON = "background"
        private const val ASKED = "asked"
        private const val CHECK_EVERY = AlarmManager.INTERVAL_FIFTEEN_MINUTES
        private const val CHECK_LASTS = 20_000L

        fun isOn(context: Context) = settings(context).getBoolean(ON, false)

        fun turnOn(context: Context) {
            settings(context).edit(commit = true) { putBoolean(ON, true) }
            startIfOn(context)
        }

        fun turnOff(context: Context) {
            settings(context).edit(commit = true) { putBoolean(ON, false) }
            alarms(context).cancel(check(context))
            context.stopService(Intent(context, BackgroundService::class.java))
        }

        /** Whether the person has been asked if they want it. Who turned it on needs no question. */
        fun wasAsked(context: Context) = settings(context).getBoolean(ASKED, false) || isOn(context)

        fun setAsked(context: Context) =
            settings(context).edit(commit = true) { putBoolean(ASKED, true) }

        fun startIfOn(context: Context) {
            if (!isOn(context)) return
            try {
                ContextCompat.startForegroundService(
                    context,
                    Intent(context, BackgroundService::class.java),
                )
            } catch (_: IllegalStateException) {
                // As in onCreate. Keep trying.
                scheduleCheck(context)
            }
        }

        /**
         * A connection can die without a sign while the phone sleeps. Every now and then
         * wake it for a moment and look.
         */
        fun check(context: Context, intent: Intent) {
            if (!isOn(context)) return
            context.getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "tacita:check")
                .acquire(CHECK_LASTS)
            startIfOn(context)
            if (intent.action == null) (context.applicationContext as App).bridge.refresh()
        }

        private fun scheduleCheck(context: Context) = alarms(context).setAndAllowWhileIdle(
            AlarmManager.ELAPSED_REALTIME_WAKEUP,
            SystemClock.elapsedRealtime() + CHECK_EVERY,
            check(context),
        )

        private fun check(context: Context) = PendingIntent.getBroadcast(
            context,
            0,
            Intent(context, WakeReceiver::class.java),
            PendingIntent.FLAG_IMMUTABLE,
        )

        private fun alarms(context: Context) = context.getSystemService(AlarmManager::class.java)

        private fun settings(context: Context) =
            context.getSharedPreferences("settings", Context.MODE_PRIVATE)
    }
}

/** Called when the phone has started, after an update of the app, and at every check. */
class WakeReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) =
        BackgroundService.check(context, intent)
}
