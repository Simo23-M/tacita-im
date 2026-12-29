package im.tacita.app

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.ContactsContract
import android.view.WindowManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine

/** The window. What it shows runs in [App.engine], which outlives it. */
class MainActivity : FlutterActivity() {
    private var onAnswer: (() -> Unit)? = null
    private var onChoice: ((Uri?) -> Unit)? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Keep messages out of the list of recent apps.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            setRecentsScreenshotEnabled(false)
        }
        app.activity = this
        // It may have been opened by a call, on a locked phone.
        showWhenLocked(app.callCovers)
        BackgroundService.startIfOn(this)
        // Not when Android recreates the window: that tap was handled long ago.
        if (savedInstanceState == null) openChat(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        openChat(intent)
    }

    override fun onDestroy() {
        if (app.activity == this) app.activity = null
        // Nobody else will answer.
        onAnswer?.invoke()
        onChoice?.invoke(null)
        super.onDestroy()
    }

    override fun provideFlutterEngine(context: Context): FlutterEngine = app.engine

    override fun shouldDestroyEngineWithHost() = false

    /** Whether a locked phone shows this window. Only for calls: chats must stay hidden. */
    fun showWhenLocked(on: Boolean) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
            setShowWhenLocked(on)
            setTurnScreenOn(on)
        } else {
            @Suppress("DEPRECATION")
            val flags = WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED or
                WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON
            if (on) window.addFlags(flags) else window.clearFlags(flags)
        }
    }

    /** Asks for a permission, unless there is one, then tells [done] whether there is. */
    fun askFor(permission: String, done: (Boolean) -> Unit) {
        val allowed = { checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED }
        if (allowed()) return done(true)
        // One question at a time.
        onAnswer?.invoke()
        onAnswer = {
            onAnswer = null
            done(allowed())
        }
        requestPermissions(arrayOf(permission), PERMISSION)
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<String>, results: IntArray) {
        super.onRequestPermissionsResult(code, permissions, results)
        if (code == PERMISSION) onAnswer?.invoke()
    }

    /** Keeps the window out of screenshots and recordings, or no longer. */
    fun hideFromCapture(on: Boolean) {
        val flag = WindowManager.LayoutParams.FLAG_SECURE
        if (on) window.addFlags(flag) else window.clearFlags(flag)
    }

    /** Keeps the screen on, or lets it turn off as usual. */
    fun stayOn(on: Boolean) {
        val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
        if (on) window.addFlags(flag) else window.clearFlags(flag)
    }

    /**
     * Lets the person choose one contact, then calls [done] with its name, or null. Android
     * shows the list, so Tacita needs no permission and never sees the other contacts.
     */
    fun pickContact(done: (String?) -> Unit) {
        val pick = Intent(Intent.ACTION_PICK, ContactsContract.Contacts.CONTENT_URI)
        choose(pick) { done(it?.let(::nameOf)) }
    }

    /**
     * Opens a screen of another app where the person chooses one thing, then calls [done] with
     * it, or null. Only one can be open: a new one takes the place of the last.
     */
    fun choose(intent: Intent, done: (Uri?) -> Unit) {
        onChoice?.invoke(null)
        onChoice = {
            onChoice = null
            done(it)
        }
        try {
            startActivityForResult(intent, CHOICE)
        } catch (_: ActivityNotFoundException) {
            onChoice?.invoke(null)
        }
    }

    override fun onActivityResult(code: Int, result: Int, data: Intent?) {
        super.onActivityResult(code, result, data)
        if (code == CHOICE) onChoice?.invoke(data?.data.takeIf { result == RESULT_OK })
    }

    private fun nameOf(contact: Uri): String? {
        val columns = arrayOf(ContactsContract.Contacts.DISPLAY_NAME_PRIMARY)
        return try {
            contentResolver.query(contact, columns, null, null, null)?.use {
                if (it.moveToFirst()) it.getString(0) else null
            }
        } catch (_: SecurityException) {
            // The app that showed the list gave no access to the choice.
            null
        }
    }

    private fun openChat(intent: Intent) {
        // The chat may come from any app. Dart ignores those that do not exist.
        intent.getStringExtra(Notices.CHAT)?.let(app.bridge::open)
        // Any app can open this window, but only the notification may open the microphone.
        if (intent.getStringExtra(Notices.ANSWER) == Notices.secret) app.answerCall()
    }

    private val app get() = application as App

    private companion object {
        const val PERMISSION = 1
        const val CHOICE = 2
    }
}
