package io.github.artcraftandroid.tooncraft.ui

import io.github.artcraftandroid.tooncraft.RunLog

/**
 * What went wrong as the Brushes popover's Import did [import], to tell; none when nothing did. A
 * file read whole takes twice its size of the memory the app may take, and one too big for that is
 * told too: an out-of-memory error is no exception, and ended the app from here.
 */
internal fun brushImportTrouble(import: () -> Unit): String? = try {
    import()
    null
} catch (e: Exception) {
    RunLog.failed("importing brushes", e)
    "The brushes couldn't be imported: ${e.message}"
} catch (e: OutOfMemoryError) {
    RunLog.failed("importing brushes", e)
    "The brushes couldn't be imported: the file is too big for the memory the app may take."
}
