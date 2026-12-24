package io.github.artcraftandroid.tooncraft.canvas

/**
 * The files plugins ask for (files.pick), on the main thread: the system's file picker shown by
 * [open] (taking the types asked for; false: it couldn't be), one at a time (an ask while it shows is
 * answered as cancelled); what is picked, or nothing, always comes back to the plugin through
 * [answer], once.
 */
internal class PluginFileAsks(
    private val open: (accept: List<String>) -> Boolean,
    private val answer: (plugin: String, request: ULong, name: String, bytes: ByteArray?) -> Unit,
) {
    /** The plugin and request the picker shows for, until it answers. */
    private var asked: Pair<String, ULong>? = null

    fun ask(plugin: String, request: ULong, accept: List<String>) {
        if (asked != null) {
            answer(plugin, request, "", null)
            return
        }
        asked = plugin to request
        // a type of file the system doesn't know, or none asked for: any
        if (!open(accept.filter { '/' in it }.ifEmpty { listOf("*/*") })) picked("", null)
    }

    /** The file picked, called [name] (null [bytes]: cancelled, or it couldn't be read). */
    fun picked(name: String, bytes: ByteArray?) {
        val (plugin, request) = asked ?: return
        asked = null
        answer(plugin, request, name, bytes)
    }
}
