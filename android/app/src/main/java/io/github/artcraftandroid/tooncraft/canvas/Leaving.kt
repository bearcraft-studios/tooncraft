package io.github.artcraftandroid.tooncraft.canvas

/**
 * Leaving the editor: its project is saved and let go of on the saver's thread ([run]), which takes
 * a while for a big one, and what is drawn meanwhile has no file to be saved to. So from [start] on
 * the editor takes no input, until what comes after the close is done and the projects screen shows.
 * Everything that closes the editor's project goes through here (Projects, a file opened with the
 * app). [post] hands back to the screen's thread, [later] too, once a save has gone on long enough to
 * say so; [tell] hears on that thread whether leaving is under way and whether to say so.
 */
internal class Leaving(
    private val run: (Runnable) -> Unit,
    private val post: (Runnable) -> Unit,
    private val later: (Runnable) -> Unit,
    private val tell: (underWay: Boolean, shown: Boolean) -> Unit,
) {
    /** How many leaves wait: a file opened with the app while Projects leaves already is a second. */
    private var waiting = 0

    /**
     * [close]s the project on the saver's thread (false: it couldn't be saved, so the editor stays),
     * then does [then] there too, the editor still taking no input, and hands what that gave to
     * [done] on the screen's thread, where the editor gives way.
     */
    fun <T> start(close: () -> Boolean, then: () -> T, done: (T) -> Unit) {
        waiting++
        tell(true, false)
        var over = false
        later(Runnable { if (!over) tell(true, true) })
        run(
            Runnable {
                var left: (() -> Unit)? = null
                try {
                    if (close()) {
                        val result = then()
                        left = { done(result) }
                    }
                } finally {
                    post(
                        Runnable {
                            over = true
                            waiting--
                            left?.invoke()
                            tell(waiting > 0, false)
                        },
                    )
                }
            },
        )
    }
}
