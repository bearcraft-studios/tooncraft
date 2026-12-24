package io.github.artcraftandroid.tooncraft.canvas

import java.io.File

/**
 * Where the undo history's oldest pictures go when memory runs short: the app's own files that no
 * backup takes, never its cache. The system clears an app's cache as it likes, most of all while
 * the app is away: an undone picture whose file was gone came back clear, and was saved so.
 */
class UndoFolder {
    private var emptied = false

    /**
     * The folder in [ownFiles]; what earlier runs left there let go of the first time a run asks (a
     * run the system ended leaves its files). Never later: the open project's undo steps are in it.
     */
    @Synchronized
    fun inside(ownFiles: File): File {
        val folder = File(ownFiles, "undo")
        if (!emptied) folder.deleteRecursively()
        emptied = true
        return folder
    }

    companion object {
        /** This run's. */
        val run = UndoFolder()
    }
}
