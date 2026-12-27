package im.tacita.app

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine

/** The window. What it shows runs in [App.engine], which outlives it. */
class MainActivity : FlutterActivity() {
    private var onAnswer: (() -> Unit)? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Keep messages out of the list of recent apps.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            setRecentsScreenshotEnabled(false)
        }
        app.activity = this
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
        super.onDestroy()
    }

    override fun provideFlutterEngine(context: Context): FlutterEngine = app.engine

    override fun shouldDestroyEngineWithHost() = false

    /** Asks to show notifications, then calls [done] whatever the answer. */
    fun askForNotifications(done: () -> Unit) {
        val permission = Manifest.permission.POST_NOTIFICATIONS
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
        ) {
            return done()
        }
        onAnswer?.invoke()
        onAnswer = {
            onAnswer = null
            done()
        }
        requestPermissions(arrayOf(permission), NOTIFICATIONS)
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<String>, results: IntArray) {
        super.onRequestPermissionsResult(code, permissions, results)
        if (code == NOTIFICATIONS) onAnswer?.invoke()
    }

    private fun openChat(intent: Intent) {
        // The chat may come from any app. Dart ignores those that do not exist.
        intent.getStringExtra(Notices.CHAT)?.let(app.bridge::open)
    }

    private val app get() = application as App

    private companion object {
        const val NOTIFICATIONS = 1
    }
}
