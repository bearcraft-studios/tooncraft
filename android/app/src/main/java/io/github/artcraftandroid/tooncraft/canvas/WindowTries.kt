package io.github.artcraftandroid.tooncraft.canvas

/**
 * Attaches the canvas to its window, tried again while it can't be: the system tells of a window
 * once, and a canvas that missed it stayed covered until the app was left and opened again. [post]
 * runs something later (milliseconds), [attach] says whether it is attached.
 */
class WindowTries(private val post: (Long, () -> Unit) -> Unit, private val attach: () -> Boolean) {
    /** The window being tried for: another, or none, ends the tries for the one before. */
    private var turn = 0

    /** A window came. */
    fun came() {
        turn++
        go(turn, 0)
    }

    /** The window went. */
    fun went() {
        turn++
    }

    private fun go(mine: Int, tries: Int) {
        if (mine != turn || attach() || tries >= MOST) return
        post(WAIT_MS) { go(mine, tries + 1) }
    }

    companion object {
        const val WAIT_MS = 250L
        const val MOST = 40
    }
}
