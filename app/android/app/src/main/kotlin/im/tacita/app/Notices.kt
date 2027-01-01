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
import androidx.core.app.Person
import java.util.UUID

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
                    // The ringtone is played apart, because it must repeat.
                    channel(CALLS, R.string.channel_calls, NotificationManager.IMPORTANCE_HIGH)
                        .apply { setSound(null, null) },
                    channel(CONNECTION, R.string.channel_connection, NotificationManager.IMPORTANCE_MIN),
                ),
            )
        }
    }

    val allowed get() = manager.areNotificationsEnabled()

    /** Whether the fixed notice is there. Android raises it above what the app asks. */
    val connectionShown
        get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
            manager.getNotificationChannel(CONNECTION)?.importance != NotificationManager.IMPORTANCE_NONE

    /** Shows or updates the notification of a chat. Rings only if [alert] is set. */
    fun show(chat: String, name: String, count: Int, alert: Boolean, news: String) {
        val text = when (news) {
            "missedCall" -> context.getString(R.string.missed_call)
            "edits" -> context.resources.getQuantityString(R.plurals.edited_messages, count, count)
            else -> context.resources.getQuantityString(R.plurals.new_messages, count, count)
        }
        // On a locked screen that hides private details, not even the name.
        val public = builder(MESSAGES).setContentTitle(text).build()
        val notification = builder(MESSAGES)
            .setContentTitle(name.ifEmpty { context.getString(R.string.app_name) })
            .setContentText(text)
            .setNumber(count)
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

    /**
     * Someone is calling. On a phone that nobody is using it opens the app, as calls do.
     */
    fun ring(name: String, video: Boolean) {
        val text = context.getString(if (video) R.string.incoming_video_call else R.string.incoming_call)
        val public = builder(CALLS).setContentTitle(text).build()
        val open = open(null)
        val style = NotificationCompat.CallStyle.forIncomingCall(person(name), decline(), answer())
        val notification = builder(CALLS)
            .setStyle(style)
            .setContentText(text)
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setPriority(NotificationCompat.PRIORITY_MAX)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(public)
            .setContentIntent(open)
            .setFullScreenIntent(open, true)
            .setOngoing(true)
            .build()
        try {
            manager.notify(RINGING, notification)
        } catch (_: SecurityException) {
            // Not allowed. It rings anyway, and the app shows who it is.
        }
    }

    fun stopRinging() = manager.cancel(RINGING)

    /** What Android requires while the microphone is in use. */
    fun call(name: String): Notification = builder(CALLS)
        .setStyle(NotificationCompat.CallStyle.forOngoingCall(person(name), decline()))
        .setContentText(context.getString(R.string.ongoing_call))
        .setCategory(NotificationCompat.CATEGORY_CALL)
        .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
        .setContentIntent(open(null))
        .setOngoing(true)
        .setSilent(true)
        .build()

    /** Android wants a name. */
    private fun person(name: String) = Person.Builder()
        .setName(name.ifEmpty { context.getString(R.string.app_name) })
        .build()

    private fun answer(): PendingIntent {
        val intent = Intent(context, MainActivity::class.java)
            .setAction(ANSWER)
            .putExtra(ANSWER, secret)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        // One left by a previous run has an old secret.
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        return PendingIntent.getActivity(context, 0, intent, flags)
    }

    private fun decline() = PendingIntent.getBroadcast(
        context,
        0,
        Intent(context, DeclineReceiver::class.java),
        PendingIntent.FLAG_IMMUTABLE,
    )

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

        /** Extra of the intent that answers a call. Its value must be [secret]. */
        const val ANSWER = "im.tacita.app.ANSWER"

        /** Known only to this program, and different every time it starts. */
        val secret = UUID.randomUUID().toString()

        /** Not 3, which is the notification of [CallService]. */
        const val RINGING = 4
        const val CALLS = "calls"
        const val MESSAGES = "messages"
        const val CONNECTION = "connection"
    }
}
