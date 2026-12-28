package im.tacita.app

/**
 * The pictures of the call, in `app/rust/src/picture.rs`. They are VP8, and each needs those
 * before it, except the ones that stand alone.
 */
object NativeVideo {
    init {
        System.loadLibrary("tacita_app")
    }

    /**
     * What to do with what the camera sees now. Zero for nothing, or how many bits each second
     * may have, below zero if the picture must stand alone.
     */
    @JvmStatic
    external fun next(): Int

    /** Sends a picture. */
    @JvmStatic
    external fun show(picture: ByteArray)

    /**
     * Waits a little for a picture of the other person. If it stands alone [size] becomes its
     * width and height, and otherwise zeros.
     */
    @JvmStatic
    external fun take(size: IntArray): ByteArray?

    /** What was taken cannot be drawn: asks for a picture that stands alone. */
    @JvmStatic
    external fun startAgain()
}
