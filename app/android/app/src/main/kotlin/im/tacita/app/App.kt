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
    private lateinit var player: Player
    private lateinit var recorder: Recorder
    private var calls: Calls? = null
    private lateinit var video: Video

    /** Whether a call covers the app. */
    val callCovers get() = calls?.covers ?: false

    fun answerCall() {
        calls?.answer()
    }

    fun declineCall() {
        calls?.decline()
    }

    override fun onCreate() {
        super.onCreate()
        // A video note that was being recorded when the app died. It is not encrypted.
        cacheDir.listFiles()?.filter { it.isFile }?.forEach { it.delete() }
    }

    val engine: FlutterEngine by lazy {
        FlutterEngine(this).also {
            bridge.attach(it.dartExecutor.binaryMessenger)
            player = Player(this, it)
            recorder = Recorder(this, it.dartExecutor.binaryMessenger)
            calls = Calls(this, it.dartExecutor.binaryMessenger)
            video = Video(this, it)
            it.dartExecutor.executeDartEntrypoint(DartEntrypoint.createDefault())
        }
    }
}
