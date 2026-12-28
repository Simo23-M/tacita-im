package im.tacita.app

/**
 * The sound of the call, in `app/rust/src/sound.rs`. Samples are 16 bits, 48,000 in a second,
 * with one channel. Without a call there is silence.
 */
object NativeSound {
    const val RATE = 48_000

    init {
        // Dart loads the same library, so both see the same call.
        System.loadLibrary("tacita_app")
    }

    /** Gives what the microphone has heard. */
    @JvmStatic
    external fun record(samples: ShortArray, count: Int)

    /** Fills [samples] with what the speaker must play now. */
    @JvmStatic
    external fun play(samples: ShortArray, count: Int)
}
