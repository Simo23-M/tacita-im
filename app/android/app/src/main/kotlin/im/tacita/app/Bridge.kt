package im.tacita.app

import android.Manifest
import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel

/** Everything Dart and Android ask each other. The other side is `lib/src/system.dart`. */
class Bridge(private val app: App) {
    private var channel: MethodChannel? = null
    private var opened: String? = null
    private val notices = Notices(app)
    private val files = Files(app)

    fun attach(messenger: BinaryMessenger) {
        channel = MethodChannel(messenger, "im.tacita.app/system").also {
            it.setMethodCallHandler(::handle)
        }
    }

    /** Remembers which chat to open until Dart, which may still be starting, asks. */
    fun open(chat: String) {
        opened = chat
        channel?.invokeMethod("opened", null)
    }

    /** Looks for messages, in case the connection was lost while the phone slept. */
    fun refresh() {
        channel?.invokeMethod("refresh", null)
    }

    private fun handle(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "share" -> {
                val send = Intent(Intent.ACTION_SEND)
                    .setType("text/plain")
                    .putExtra(Intent.EXTRA_TEXT, call.arguments<String>())
                show(Intent.createChooser(send, null))
                result.success(null)
            }
            "openLink" -> {
                val link = Uri.parse(call.arguments<String>())
                result.success(show(Intent(Intent.ACTION_VIEW, link)))
            }
            "describe" -> result.success(
                "${Build.MANUFACTURER} ${Build.MODEL}, Android ${Build.VERSION.RELEASE}",
            )
            "pick" -> files.pick(video = call.argument<Boolean>("video")!!, result)
            "pickFile" -> files.pickAny(result)
            "saveFile" -> files.save(
                name = call.argument<String>("name")!!,
                type = call.argument<String>("type")!!,
                data = call.argument<ByteArray>("data")!!,
                result = result,
            )
            "copyPath" -> result.success(files.newCopy().path)
            "saveCopy" -> files.saveCopy(call.arguments as String, result)
            "pickCopy" -> files.pickCopy(result)
            "dropCopy" -> {
                files.newCopy()
                result.success(null)
            }
            "canRecognise" -> result.success(canRecognise(app))
            "recognise" -> app.activity?.recognise(call.arguments()!!, result::success)
                ?: result.success(false)
            "pickContact" -> app.activity?.pickContact(result::success) ?: result.success(null)
            "takeOpened" -> {
                result.success(opened)
                opened = null
            }
            "status" -> result.success(status())
            "turnOn" -> turnOn(result)
            "asked" -> {
                BackgroundService.setAsked(app)
                result.success(status())
            }
            "hideFromCapture" -> {
                app.activity?.hideFromCapture(call.arguments<Boolean>()!!)
                result.success(null)
            }
            "turnOff" -> {
                BackgroundService.turnOff(app)
                notices.cancelAll()
                result.success(status())
            }
            "allowBattery" -> {
                askForBattery()
                result.success(null)
            }
            "notificationSettings" -> {
                show(
                    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS)
                        .setData(Uri.fromParts("package", app.packageName, null)),
                )
                result.success(null)
            }
            // An app may not hide this notice. The person may, there.
            "noticeSettings" -> {
                show(
                    Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
                        .putExtra(Settings.EXTRA_APP_PACKAGE, app.packageName)
                        .putExtra(Settings.EXTRA_CHANNEL_ID, Notices.CONNECTION),
                )
                result.success(null)
            }
            "notify" -> {
                notices.show(
                    chat = call.argument<String>("chat")!!,
                    name = call.argument<String>("name")!!,
                    unread = call.argument<Int>("unread")!!,
                    alert = call.argument<Boolean>("alert")!!,
                    missedCall = call.argument<Boolean>("missedCall")!!,
                )
                result.success(null)
            }
            "cancel" -> {
                notices.cancel(call.arguments<String>()!!)
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }

    private fun turnOn(result: MethodChannel.Result) {
        val finish = { _: Boolean ->
            // Without permission it would work unseen, which is worse than not working.
            if (notices.allowed) BackgroundService.turnOn(app)
            result.success(status())
        }
        val activity = app.activity
        if (activity == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            return finish(true)
        }
        activity.askFor(Manifest.permission.POST_NOTIFICATIONS, finish)
    }

    private fun status() = mapOf(
        "on" to BackgroundService.isOn(app),
        "asked" to BackgroundService.wasAsked(app),
        "allowed" to notices.allowed,
        "notice" to notices.connectionShown,
        "battery" to app.getSystemService(PowerManager::class.java)
            .isIgnoringBatteryOptimizations(app.packageName),
    )

    // Meant for apps like this one, which cannot rely on Google's push service.
    @SuppressLint("BatteryLife")
    private fun askForBattery() {
        show(
            Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS)
                .setData(Uri.fromParts("package", app.packageName, null)),
        )
    }

    /** Some phones lack a screen of the settings, or a browser. Tells whether it is there. */
    private fun show(intent: Intent): Boolean {
        val activity = app.activity ?: return false
        try {
            activity.startActivity(intent)
            return true
        } catch (_: ActivityNotFoundException) {
            return false
        }
    }
}
