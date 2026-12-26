package im.tacita.app

import android.app.Application
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.embedding.engine.dart.DartExecutor.DartEntrypoint

/**
 * Holds the only engine. It runs the core, and with it the connection to the relay, so
 * both the window and [BackgroundService] need it, in any order.
 */
class App : Application() {
    var activity: MainActivity? = null

    val bridge by lazy { Bridge(this) }

    val engine: FlutterEngine by lazy {
        FlutterEngine(this).also {
            bridge.attach(it.dartExecutor.binaryMessenger)
            it.dartExecutor.executeDartEntrypoint(DartEntrypoint.createDefault())
        }
    }
}
