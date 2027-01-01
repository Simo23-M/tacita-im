package im.tacita.app

import android.Manifest
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.view.TextureRegistry.SurfaceProducer

/** The pictures of a call. The other side is `lib/src/video.dart`. */
class Video(private val app: App, private val engine: FlutterEngine) {
    private val channel = MethodChannel(engine.dartExecutor.binaryMessenger, "im.tacita.app/video")
    private var camera: CallCamera? = null
    private val views = mutableMapOf<Int, CallView>()

    init {
        channel.setMethodCallHandler(::handle)
    }

    private fun handle(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "allow" -> {
                val activity = app.activity ?: return result.success(false)
                activity.askFor(Manifest.permission.CAMERA, result::success)
            }
            "film" -> film(call.argument<Boolean>("front")!!, result)
            "stop" -> {
                stop()
                result.success(null)
            }
            "look" -> {
                val lane = call.arguments as Int
                val screen = engine.renderer.createSurfaceProducer()
                views[lane] = CallView(lane, screen) { width, height ->
                    tell("seen", mapOf("lane" to lane, "width" to width, "height" to height))
                }
                result.success(screen.id())
            }
            "lookAway" -> {
                views.remove(call.arguments as Int)?.close()
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }

    private fun film(front: Boolean, result: MethodChannel.Result) {
        stop()
        val activity = app.activity ?: return result.success(null)
        val screen = engine.renderer.createSurfaceProducer()
        val camera = CallCamera(activity, screen, object : CallCamera.Listener {
            override fun onSize(width: Int, height: Int) =
                tell("filmed", mapOf("width" to width, "height" to height))

            override fun onBroken() = channel.invokeMethod("broken", null)
        })
        this.camera = camera
        camera.open(front) { opened ->
            // It may have been closed in the meantime, and with it the screen.
            val mine = this.camera == camera
            if (!opened && mine) stop()
            result.success(if (opened && mine) screen.id() else null)
        }
    }

    private fun stop() {
        camera?.close()
        camera = null
    }

    private fun tell(what: String, size: Map<String, Int>) = channel.invokeMethod(what, size)
}
