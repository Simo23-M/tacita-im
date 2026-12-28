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
     * What to do with what the camera sees now. Zero for nothing, or the longest side of the
     * picture in the highest 32 bits, and how many bits each second may have in the others.
     * Below zero if the picture must stand alone.
     */
    @JvmStatic
    external fun next(): Long

    /** Sends a picture. */
    @JvmStatic
    external fun show(picture: ByteArray)

    /**
     * Waits a little for a picture of the person in this [lane]. If it stands alone [size]
     * becomes its width and height, and otherwise zeros.
     */
    @JvmStatic
    external fun take(lane: Int, size: IntArray): ByteArray?

    /** What was taken cannot be drawn: asks for a picture that stands alone. */
    @JvmStatic
    external fun startAgain(lane: Int)
}
