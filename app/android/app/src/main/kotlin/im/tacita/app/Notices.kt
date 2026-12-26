package im.tacita.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat

/**
 * The notifications. They say who wrote, never what: Android may keep a history of them
 * and show them to other apps.
 */
class Notices(private val context: Context) {
    private val manager = NotificationManagerCompat.from(context)

    init {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            manager.createNotificationChannels(
                listOf(
                    channel(MESSAGES, R.string.channel_messages, NotificationManager.IMPORTANCE_HIGH),
                    channel(CONNECTION, R.string.channel_connection, NotificationManager.IMPORTANCE_MIN),
                ),
            )
        }
    }

    val allowed get() = manager.areNotificationsEnabled()

    /** Shows or updates the notification of a chat. Rings only if [alert] is set. */
    fun show(chat: String, name: String, unread: Int, alert: Boolean) {
        val text = context.resources.getQuantityString(R.plurals.new_messages, unread, unread)
        // On a locked screen that hides private details, not even the name.
        val public = builder(MESSAGES).setContentTitle(text).build()
        val notification = builder(MESSAGES)
            .setContentTitle(name.ifEmpty { context.getString(R.string.app_name) })
            .setContentText(text)
            .setNumber(unread)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setDefaults(NotificationCompat.DEFAULT_ALL)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(public)
            .setContentIntent(open(chat))
            .setAutoCancel(true)
            .setSilent(!alert)
            .build()
        try {
            manager.notify(chat, MESSAGE, notification)
        } catch (_: SecurityException) {
            // The permission was just taken away.
        }
    }

    fun cancel(chat: String) = manager.cancel(chat, MESSAGE)

    fun cancelAll() = manager.cancelAll()

    /** What Android requires while the app works in the background. */
    fun connection(): Notification = builder(CONNECTION)
        .setContentTitle(context.getString(R.string.connection))
        .setPriority(NotificationCompat.PRIORITY_MIN)
        .setContentIntent(open(null))
        .setOngoing(true)
        .setShowWhen(false)
        .build()

    private fun builder(channel: String) = NotificationCompat.Builder(context, channel)
        .setSmallIcon(R.drawable.ic_notification)
        .setColor(context.getColor(R.color.icon_background))

    private fun open(chat: String?): PendingIntent {
        val intent = Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (chat != null) {
            intent.putExtra(CHAT, chat)
            // Extras alone do not tell two intents apart.
            intent.data = Uri.fromParts("chat", chat, null)
        }
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        return PendingIntent.getActivity(context, 0, intent, flags)
    }

    private fun channel(id: String, name: Int, importance: Int) =
        NotificationChannel(id, context.getString(name), importance)

    companion object {
        /** Extra of the intent that opens a chat. */
        const val CHAT = "chat"
        const val MESSAGE = 2
        const val MESSAGES = "messages"
        const val CONNECTION = "connection"
    }
}
