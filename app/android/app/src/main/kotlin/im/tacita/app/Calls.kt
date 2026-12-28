package im.tacita.app

import android.Manifest
import android.app.KeyguardManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.PowerManager
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel

/** What the phone does for calls. The other side is `lib/src/calls.dart`. */
class Calls(private val app: App, messenger: BinaryMessenger) {
    private val channel = MethodChannel(messenger, "im.tacita.app/calls")
    private val notices = Notices(app)
    private val ringer = Ringer(app)
    private var sound: CallSound? = null
    private var ringing = false
    private var loud = false
    private var watched = false

    // Turns the screen off near the ear, where the cheek would touch the buttons.
    private val nearEar = app.getSystemService(PowerManager::class.java)
        .takeIf { it.isWakeLockLevelSupported(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK) }
        ?.newWakeLock(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK, "tacita:call")
        ?.also { it.setReferenceCounted(false) }

    /** Whether a call covers the app, so that nothing else is seen on a locked phone. */
    var covers = false
        private set

    init {
        channel.setMethodCallHandler(::handle)
    }

    fun answer() = channel.invokeMethod("answer", null)

    fun decline() = channel.invokeMethod("decline", null)

    private fun handle(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "allow" -> {
                val activity = app.activity ?: return result.success(false)
                activity.askFor(Manifest.permission.RECORD_AUDIO, result::success)
                return
            }
            "unlock" -> return unlock(result)
            "ring" -> ring(
                call.argument<String>("name")!!,
                call.argument<Boolean>("video")!!,
                call.argument<Boolean>("notice")!!,
            )
            "start" -> start(call.argument<String>("name")!!)
            "talk" -> return result.success(sound?.record() ?: false)
            "loud" -> {
                loud = call.arguments<Boolean>()!!
                route()
            }
            "watch" -> {
                watched = call.arguments<Boolean>()!!
                app.activity?.stayOn(watched)
                route()
            }
            "stop" -> stop()
            "cover" -> {
                covers = call.arguments<Boolean>()!!
                app.activity?.showWhenLocked(covers)
            }
            else -> return result.notImplemented()
        }
        result.success(null)
    }

    private fun ring(name: String, video: Boolean, notice: Boolean) {
        if (!ringing) ringer.start()
        ringing = true
        if (notice) notices.ring(name, video) else notices.stopRinging()
    }

    private fun stopRinging() {
        if (ringing) ringer.stop()
        ringing = false
        notices.stopRinging()
    }

    private fun start(name: String) {
        stopRinging()
        CallService.start(app, name)
        sound = sound ?: CallSound(app).also { it.play() }
        route()
    }

    private fun route() {
        sound?.loud = loud
        sound?.watched = watched
        watchEar(!loud && !watched)
    }

    private fun stop() {
        stopRinging()
        CallService.stop(app)
        watchEar(false)
        loud = false
        sound?.close()
        sound = null
    }

    private fun watchEar(on: Boolean) {
        val lock = nearEar ?: return
        if (on && sound != null) {
            lock.acquire(LONGEST)
        } else if (lock.isHeld) {
            // Not while still at the ear.
            lock.release(PowerManager.RELEASE_FLAG_WAIT_FOR_NO_PROXIMITY)
        }
    }

    private fun unlock(result: MethodChannel.Result) {
        val keyguard = app.getSystemService(KeyguardManager::class.java)
        val activity = app.activity
        if (!keyguard.isKeyguardLocked) return result.success(true)
        if (activity == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
            return result.success(false)
        }
        keyguard.requestDismissKeyguard(
            activity,
            object : KeyguardManager.KeyguardDismissCallback() {
                override fun onDismissSucceeded() = result.success(true)

                override fun onDismissCancelled() = result.success(false)

                override fun onDismissError() = result.success(false)
            },
        )
    }

    private companion object {
        /** Android asks for a limit, in case the app forgets: 12 hours. */
        const val LONGEST = 12 * 60 * 60 * 1000L
    }
}

/** The button of a notification that ends or declines the call. */
class DeclineReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        (context.applicationContext as App).declineCall()
    }
}
