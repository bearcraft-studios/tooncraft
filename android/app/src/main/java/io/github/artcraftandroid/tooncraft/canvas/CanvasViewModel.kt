package io.github.artcraftandroid.tooncraft.canvas

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.asImageBitmap
import android.app.Application
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.provider.OpenableColumns
import android.util.Log
import androidx.core.content.FileProvider
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import io.github.artcraftandroid.tooncraft.core.ExportResult
import io.github.artcraftandroid.tooncraft.core.FileException
import io.github.artcraftandroid.tooncraft.core.ImportPath
import io.github.artcraftandroid.tooncraft.core.LibraryWork
import io.github.artcraftandroid.tooncraft.core.exportCheckCopied
import io.github.artcraftandroid.tooncraft.core.exportOverlay
import io.github.artcraftandroid.tooncraft.core.exportSaveChoices
import io.github.artcraftandroid.tooncraft.core.libraryWorkTitle
import io.github.artcraftandroid.tooncraft.core.ProjectLibrary
import io.github.artcraftandroid.tooncraft.core.ProjectConfig
import io.github.artcraftandroid.tooncraft.core.ProjectsImportReport
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.SettingsTab
import io.github.artcraftandroid.tooncraft.core.projectsImportEndings
import io.github.artcraftandroid.tooncraft.export.ExportWork
import io.github.artcraftandroid.tooncraft.ui.Look
import io.github.artcraftandroid.tooncraft.ui.copyPicked
import io.github.artcraftandroid.tooncraft.ui.displayName
import io.github.artcraftandroid.tooncraft.ui.failureText
import io.github.artcraftandroid.tooncraft.ui.readOrNone
import java.io.File
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Keeps the core's session and the projects' library across configuration changes (turning the
 * tablet, a new density), and tells the interface when to read them again. The projects live in
 * the app's own files (`projects/`, one file each): the one open when the app last went away opens
 * again; otherwise the app starts on the projects screen. The open project is saved when the core's
 * clock says (every 30 seconds while the app is in front and something changed), whenever the app
 * stops being in front, and when the editor goes back to the projects: always on one thread of its
 * own at background priority, one save after another, so drawing and playback never wait for one.
 */
class CanvasViewModel(app: Application) : AndroidViewModel(app) {
    /** The project open in the editor. */
    val session: Session = Session()

    private val screen = Handler(Looper.getMainLooper())

    /** Everything handed back to the screen's thread goes through here: none of it asks a session already closed. */
    private val main = UntilClosed { work, ms -> screen.postDelayed(work, ms) }

    /** [work], begun on a thread of the caller's own, unless the app has closed (see [UntilClosed.whileOpen]). */
    fun whileOpen(work: () -> Unit) = main.whileOpen(work)

    /**
     * The plugins (crates/core plugins.rs), kept in the app's own files (`plugins/`), working on the
     * session: woken from a plugin's thread when one changed something the interface shows, read
     * again on the main thread then.
     */
    val plugins: io.github.artcraftandroid.tooncraft.core.Plugins =
        io.github.artcraftandroid.tooncraft.core.Plugins(File(app.filesDir, "plugins").absolutePath).also { p ->
            session.usePlugins(p)
            p.usePlatform(AndroidPluginPlatform(
                wakeUp = { main.post { pluginsWoke() } },
                askFile = { plugin, request, accept -> main.post { askPluginFile(plugin, request, accept) } },
                askFolder = { plugin, request -> main.post { askPluginFolder(plugin, request) } },
            ))
            // the folders picked for plugins' folder controls, through the system's document trees
            p.useFolderAccess(SystemFolders(app))
        }

    /** The plugin store's download asked about, waiting for Install or Cancel, and what the store has to tell (null: nothing). */
    var storeOffer by mutableStateOf<io.github.artcraftandroid.tooncraft.core.PluginOffer?>(null)
    var storeTold by mutableStateOf<String?>(null)

    /** The plugin store (crates/core plugins/registry.rs), kept beside the plugins; made when the Plugins page first shows. */
    val pluginBrowse: PluginBrowse by lazy {
        PluginBrowse(
            io.github.artcraftandroid.tooncraft.core.PluginRegistry(plugins, File(app.filesDir, "plugin-store").absolutePath, StoreNetwork),
            viewModelScope,
            tell = { storeTold = it },
            offered = { storeOffer = it },
            installed = { pluginsChanged() },
        )
    }

    /** Moves on whenever the plugins may have changed what the interface shows. */
    var pluginsVersion by mutableIntStateOf(0)
        private set

    /** The plugins' list or a card changed here: read again. */
    fun pluginsChanged() {
        pluginsVersion++
        // a plugin may have set the interface's colours
        Look.follow(session)
        changed()
    }

    /** A plugin changed something: the commands only the interface can do done, as their keys do them. */
    private fun pluginsWoke() {
        for (shortcut in plugins.takeCommands()) interfaceShortcut(shortcut)
        // what a plugin posted to its web panel's page, handed to the page
        val scripts = plugins.takeWebScripts()
        if (scripts.isNotEmpty()) webPanelRuns?.invoke(scripts)
        // plugins brought projects in or changed them: the projects screen looks again
        if (plugins.takeGalleryChanged()) changed()
        pluginsChanged()
    }

    /** Opens the system's file picker for a plugin's ask (MainActivity's), true if it opened; null while there is no activity. */
    var openPluginFilePicker: ((accept: List<String>) -> Boolean)? = null

    /** The files plugins ask for (files.pick): what is picked, or nothing, goes back to the plugin. */
    private val pluginFiles = PluginFileAsks(
        open = { openPluginFilePicker?.invoke(it) == true },
        answer = { plugin, request, name, bytes ->
            plugins.filePicked(plugin, request, name, bytes)
            pluginsChanged()
        },
    )

    private fun askPluginFile(plugin: String, request: ULong, accept: List<String>) = pluginFiles.ask(plugin, request, accept)

    /** The file picked at [uri] for the plugin that asked (null: cancelled), read off the main thread. */
    fun pluginFilePicked(uri: Uri?) {
        val app = getApplication<Application>()
        if (uri == null) return pluginFiles.picked("", null)
        Thread {
            val bytes = readOrNone({ app.contentResolver.openInputStream(uri) }) { io.github.artcraftandroid.tooncraft.RunLog.failed("reading a file picked for a plugin", it) }
            val name = runCatching { displayName(app, uri) }.getOrDefault("picked")
            main.post { pluginFiles.picked(name, bytes) }
        }.start()
    }

    /** Opens the system's folder picker for a plugin's ask (MainActivity's), true if it opened; null while there is no activity. */
    var openPluginFolderPicker: (() -> Boolean)? = null

    /** The plugin and request the folder picker shows for, until it answers. */
    private var pluginFolderAsk: Pair<String, ULong>? = null

    /**
     * A plugin asked for a folder (files.pick_folder), on the main thread: the system's folder picker shown, one at a
     * time (an ask while it shows is answered as cancelled); what is picked, or nothing, always comes back to the plugin.
     */
    private fun askPluginFolder(plugin: String, request: ULong) {
        if (pluginFolderAsk != null) {
            plugins.pluginFolderPicked(plugin, request, null, "")
            return
        }
        pluginFolderAsk = plugin to request
        if (openPluginFolderPicker?.invoke() != true) pluginFolderPicked(null)
    }

    /** The folder picked at [tree] for the plugin that asked (null: cancelled): its permission kept, then granted to the plugin, shown on its card and told it. */
    fun pluginFolderPicked(tree: Uri?) {
        val (plugin, request) = pluginFolderAsk ?: return
        pluginFolderAsk = null
        val app = getApplication<Application>()
        val kept = tree != null && runCatching { app.contentResolver.takePersistableUriPermission(tree, SystemFolders.KEPT) }
            .onFailure { Log.w("ToonCraft", "keeping a folder's permission for a plugin", it) }
            .isSuccess
        if (kept && tree != null) {
            plugins.pluginFolderPicked(plugin, request, tree.toString(), SystemFolders.shownName(app, tree) ?: "Folder")
        } else {
            plugins.pluginFolderPicked(plugin, request, null, "")
        }
        pluginsChanged()
    }

    /** Runs scripts in a plugin's web panel's page, while its WebView is there (set by it). */
    var webPanelRuns: ((List<String>) -> Unit)? = null

    /** Image [asset] of plugin [plugin], whose drawn panel shows, decoded once and kept (null: none, or it doesn't decode). */
    fun drawnPanelImage(plugin: String, asset: String): androidx.compose.ui.graphics.ImageBitmap? =
        drawnImages.getOrPut("$plugin/$asset") {
            plugins.drawnPanelImage(asset)?.let { bytes ->
                android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
            }
        }

    /** A drawn panel's images, decoded once, by plugin and path. */
    private val drawnImages = HashMap<String, androidx.compose.ui.graphics.ImageBitmap?>()

    /** No drawn panel shows: its images let go of. */
    fun forgetDrawnImages() = drawnImages.clear()

    /** What the interface does itself for [shortcut] (a key, or a plugin's command): its pages, panels and fullscreen. */
    fun interfaceShortcut(shortcut: io.github.artcraftandroid.tooncraft.core.Shortcut) {
        when (shortcut) {
            io.github.artcraftandroid.tooncraft.core.Shortcut.Fullscreen -> fullscreen = !fullscreen
            io.github.artcraftandroid.tooncraft.core.Shortcut.Settings -> openSettings(toFill = false)
            io.github.artcraftandroid.tooncraft.core.Shortcut.Export -> openExport()
            io.github.artcraftandroid.tooncraft.core.Shortcut.Library -> openLibrary()
            io.github.artcraftandroid.tooncraft.core.Shortcut.ColourPicker,
            io.github.artcraftandroid.tooncraft.core.Shortcut.DrawingLayerList,
            io.github.artcraftandroid.tooncraft.core.Shortcut.Properties,
            io.github.artcraftandroid.tooncraft.core.Shortcut.CloseMenu,
            -> panelKey(shortcut)
            else -> {}
        }
    }

    /** The projects screen's library (the project file kept before it joins it). */
    val library: ProjectLibrary = ProjectLibrary(File(app.filesDir, "projects").absolutePath).also { plugins.useProjectLibrary(it) }

    /** The projects screen shows (else the editor). */
    var showingProjects by mutableStateOf(false)

    /** Something went wrong, to say on the projects screen. */
    var message by mutableStateOf<String?>(null)

    /** The log couldn't be made ready to share from the editor's Help card: what to say. */
    var logTrouble by mutableStateOf<String?>(null)

    /** A project an Import made, for the projects screen to scroll into sight. */
    var showItem by mutableStateOf<String?>(null)

    /** The damaged project whose popover shows on the projects screen, and where its picture is. */
    var damaged by mutableStateOf<io.github.artcraftandroid.tooncraft.ui.DamagedAt?>(null)

    /** Each cell's picture as last laid out, for the popover Edit opens. */
    val pictures = HashMap<String, io.github.artcraftandroid.tooncraft.ui.DamagedAt>()

    /** A title-only alert the projects screen shows for a while (a restore that couldn't be made). */
    var notice by mutableStateOf<String?>(null)

    /** What a tap (or Edit) on a cell came to: a project opened, or a damaged one's popover at [picture]. */
    fun tapped(outcome: io.github.artcraftandroid.tooncraft.core.TapOutcome, picture: io.github.artcraftandroid.tooncraft.ui.DamagedAt) {
        when (outcome) {
            is io.github.artcraftandroid.tooncraft.core.TapOutcome.OpenProject -> open(outcome.path)
            is io.github.artcraftandroid.tooncraft.core.TapOutcome.DamagedMenu -> damaged = picture
            is io.github.artcraftandroid.tooncraft.core.TapOutcome.OpenElsewhere -> message = outcome.told
            else -> {}
        }
        changed()
    }

    /** The thread saves run on: one at a time, below the screen's threads (see [SaverThread]). */
    private val saver: ExecutorService = Executors.newSingleThreadExecutor { job ->
        Thread({
            Process.setThreadPriority(SaverThread.PRIORITY)
            job.run()
        }, "tooncraft-save")
    }

    /** The clock's save waits on the saver (none is asked for again until it has run). */
    private val autosaveWaiting = AtomicBoolean(false)

    /** The app is in front: the clock's saves are looked at. */
    private var autosaving = false

    private val autosaveTick = object : Runnable {
        override fun run() {
            if (!autosaving) return
            val due = session.autosaveDue()
            if (due != null && due <= 0.0 && autosaveWaiting.compareAndSet(false, true)) {
                saver.execute {
                    try {
                        session.autosave()
                    } catch (e: FileException) {
                        Log.e(TAG, "saving the project", e)
                        saveFailed()
                    } finally {
                        autosaveWaiting.set(false)
                    }
                }
            }
            // looked at every second at most: a save the core makes due at once (a scene opened) goes soon
            screen.postDelayed(this, ((due ?: 1.0) * 1000.0).toLong().coerceIn(250L, 1_000L))
        }
    }

    /** The app came to the front: the clock's saves start being looked at. */
    fun resumeAutosave() {
        if (autosaving) return
        autosaving = true
        screen.post(autosaveTick)
    }

    /** The app stopped being in front: no clock saves until it is again. */
    fun pauseAutosave() {
        autosaving = false
        screen.removeCallbacks(autosaveTick)
    }

    /** The bars hidden (the fullscreen button, or its shortcut). */
    var fullscreen by mutableStateOf(false)

    /** The Settings sheet shows, on this tab (at the Fill card when [settingsToFill]). */
    var settingsTab by mutableStateOf<SettingsTab?>(null)

    /** A Help page shows over the screen (its row's place in the Help card), or Leave a Review's question. */
    var helpPage by mutableStateOf<UInt?>(null)
    var helpAsking by mutableStateOf(false)
    var settingsToFill by mutableStateOf(false)

    /** Opens Settings: on the tab last shown, or (the fill tool's More) Tools at the Fill card. */
    fun openSettings(toFill: Boolean) {
        settingsToFill = toFill
        settingsTab = if (toFill) SettingsTab.TOOLS else session.settingsTab()
    }

    /** The Export page shows. */
    var exporting by mutableStateOf(false)

    /** The Export page's work, kept here while the page goes and comes back (see [ExportWork]). */
    val export = ExportWork({ Thread(it, "tooncraft-export").start() }, { job -> post { job.run() } })

    /**
     * Opens the system's picker of where an export is saved, under a name to start from; false if it
     * couldn't. The activity's: its answer comes even to an app the system ended meanwhile.
     */
    var openExportPlacePicker: ((String) -> Boolean)? = null

    /** The export's file while the picker of its place is in front, kept past the app's end. */
    private val exportKept = app.getSharedPreferences("export", Context.MODE_PRIVATE)

    /** [file] (what [result] made) to be saved where the user picks. */
    fun saveExport(file: File?, result: ExportResult) {
        exportKept.edit().putString(EXPORT_FILE, file?.absolutePath).commit()
        if (openExportPlacePicker?.invoke(file?.name ?: result.fileName) != true) exportPlacePicked(null)
    }

    /**
     * The place picked for the export ([uri]; none: called off, and the alert asks again). The file is
     * copied there off the app's thread (a long movie takes a while); one that fails, or whose export
     * is gone, leaves no empty or half-written file and is told.
     */
    fun exportPlacePicked(uri: Uri?) {
        val file = exportKept.getString(EXPORT_FILE, null)?.let { File(it) }
        exportKept.edit().remove(EXPORT_FILE).apply()
        if (uri == null) return exportUnsaved()
        export.saving = true
        val app = getApplication<Application>()
        val resolver = app.contentResolver
        Thread {
            // (a file already there may be the one picked: it stays unless something was written over it)
            var written = false
            val failed = runCatching {
                val from = file?.takeIf { it.exists() } ?: error("What was exported is no longer there. Export it again.")
                val out = resolver.openOutputStream(uri, "wt") ?: error("the place picked can't be written")
                written = true
                out.use { o -> from.inputStream().use { exportCheckCopied(from.length().toULong(), it.copyTo(o).toULong()) } }
            }.exceptionOrNull()
            if (failed != null) {
                val empty = runCatching { resolver.openFileDescriptor(uri, "r")?.use { it.statSize == 0L } }.getOrNull() == true
                if (written || empty) runCatching { android.provider.DocumentsContract.deleteDocument(resolver, uri) }
            }
            post {
                export.saving = false
                if (failed == null) {
                    export.made = null
                } else {
                    io.github.artcraftandroid.tooncraft.RunLog.failed("saving the export", failed)
                    val text = failureText(failed, app.cacheDir.usableSpace)
                    // (the app started again since: its projects screen may show, or the editor without the page)
                    if (showingProjects) {
                        message = "The export couldn't be saved: $text"
                    } else {
                        if (!exporting) openExport()
                        export.alert = Triple("Export", text, listOf("OK" to false))
                    }
                }
            }
        }.start()
    }

    /** The alert when what was made went nowhere: its buttons save it to the gallery or a folder, or let it go. */
    fun exportUnsaved() {
        val result = export.made ?: return
        val o = exportOverlay()
        export.choices = exportSaveChoices(result, android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.Q)
        export.alert = Triple(o.unsavedTitle, o.unsavedMessage, export.choices.map { it.label to it.destructive })
    }

    /** The effect being renamed in place: the row's (or the drawing layer's) effects, its id. */
    var renamingEffect by mutableStateOf<Pair<Boolean, ULong>?>(null)

    /** The Library sheet shows. */
    var clipLibrary by mutableStateOf(false)
        private set

    /** Opens the Library sheet: on the tab it was left on, out of select mode, no search. */
    fun openLibrary() {
        session.openClipLibrary()
        clipLibrary = true
        changed()
    }

    fun closeLibrary() {
        clipLibrary = false
        // the Library's Export: the page on what it asked for
        if (session.openLibraryExport()) exporting = true
        changed()
    }

    /** Opens the Export page on the project as it is. */
    fun openExport() {
        session.exportOpen()
        exporting = true
        changed()
    }

    /** Runs [block] on the main thread, then reads the session again. */
    fun post(block: () -> Unit) {
        main.post {
            block()
            changed()
        }
    }

    /** Moves on whenever the session may have changed: what the interface shows is read again. */
    var version by mutableIntStateOf(0)
        private set

    /** The last key for the editor's own panels and menus (the colour picker, the Layers panel,
     * Properties, Close Menu), and a count moving on with each, for the editor to act on. */
    var panelShortcut: io.github.artcraftandroid.tooncraft.core.Shortcut? = null
        private set
    var panelKeys by mutableIntStateOf(0)
        private set

    fun panelKey(shortcut: io.github.artcraftandroid.tooncraft.core.Shortcut) {
        panelShortcut = shortcut
        panelKeys++
    }

    /**
     * A pen's side buttons as [source] tells now, [held] (any) or not: a press does what Settings ›
     * Gestures › Pen Button says (the core's), the colour picker shown when it says so.
     */
    fun penButtons(source: io.github.artcraftandroid.tooncraft.core.PenButtonSource, held: Boolean) {
        when (session.penButtons(source, held)) {
            io.github.artcraftandroid.tooncraft.core.PenButtonOutcome.SHOW_COLOUR_PICKER -> panelKey(io.github.artcraftandroid.tooncraft.core.Shortcut.ColourPicker)
            io.github.artcraftandroid.tooncraft.core.PenButtonOutcome.TOOL_CHANGED -> changed()
            io.github.artcraftandroid.tooncraft.core.PenButtonOutcome.NOTHING -> {}
        }
    }

    /**
     * The notice over the canvas (the core's, each taken once: an open area the fill tool found,
     * the step an undo took back, a plugin's), and a count telling one from the next of the same
     * words. Taken at every change, whatever made it, the plugins' wakes included: a notice a
     * plugin gave from its own thread showed only if the editor happened to be drawn again after it.
     */
    var canvasNotice by mutableStateOf<Pair<io.github.artcraftandroid.tooncraft.core.Notice, Int>?>(null)

    fun changed() {
        version++
        session.takeNotice()?.let { canvasNotice = it to ((canvasNotice?.second ?: 0) + 1) }
        // a Paste asked for the picture another app copied: read in off this thread, then pasted
        if (session.takeSystemPaste()) pasteFromClipboard()
    }

    /** Tells the core whether the system's clipboard holds a picture another app copied, and which copy (in front only: the system lets only the app in front read it). */
    fun lookAtClipboard() {
        val clipboard = getApplication<Application>().getSystemService(ClipboardManager::class.java) ?: return
        val desc = runCatching { clipboard.primaryClipDescription }.getOrNull()
        val picture = desc != null && (0 until desc.mimeTypeCount).any { desc.getMimeType(it).startsWith("image/") }
        session.noteSystemPicture(if (picture) desc!!.timestamp.toULong() else null)
    }

    /** The clipboard's picture read in (its file's bytes) and pasted as a layer of its own. */
    private fun pasteFromClipboard() {
        val app = getApplication<Application>()
        val uri = runCatching {
            val clip = app.getSystemService(ClipboardManager::class.java)?.primaryClip
            (0 until (clip?.itemCount ?: 0)).firstNotNullOfOrNull { clip?.getItemAt(it)?.uri }
        }.getOrNull()
        if (uri == null) {
            // gone since: Paste takes what was copied here
            session.noteSystemPicture(null)
            if (session.paste()) changed()
            return
        }
        // read on a thread of its own: another app's file may be slow to come (or never come), and
        // the saver's thread must stay free for saves and for leaving the editor
        Thread {
            val bytes = runCatching { app.contentResolver.openInputStream(uri)?.use { it.readBytes() } }.getOrNull()
            main.post {
                if (bytes != null && session.pastePicture(bytes)) {
                    changed()
                } else {
                    message = "The picture on the clipboard couldn't be pasted"
                }
            }
        }.apply { name = "tooncraft-paste" }.start()
    }

    /** Moves on with each pointer move on the canvas: what follows a drag (the transform tool's gizmo) is read again. */
    var moves by mutableIntStateOf(0)
        private set

    fun moved() {
        moves++
    }

    /**
     * Moves on as the canvas's window comes (attached) and goes: the cover over the canvas (see
     * `CanvasCoverOverlay`) looks again whether its window has shown a frame.
     */
    var canvasWindows by mutableIntStateOf(0)
        private set

    fun canvasWindowChanged() {
        canvasWindows++
    }

    /** A project is being opened: the projects screen shows "Opening" over it until it is. */
    var opening by mutableStateOf(false)
        private set

    /** The thread projects are opened on: reading a large one takes a while, and the screen never waits for it. */
    private val openThread: ExecutorService = Executors.newSingleThreadExecutor { job -> Thread(job, "tooncraft-open") }
    private val opener = Opener({ openThread.execute(it) }, { main.post(it) })

    init {
        // the brush library and the brushes each tool holds, kept in the app's files
        session.setBrushFolder(File(app.filesDir, "brushes").absolutePath)
        // the palettes, the recent colours and the colour picker's page, beside the brushes
        session.setPaletteFolder(File(app.filesDir, "palettes").absolutePath)
        // the undo history's oldest pictures, moved out of memory past its share
        session.setUndoFolder(UndoFolder.run.inside(app.noBackupFilesDir).absolutePath)
        // the settings the core keeps (the fill tool's among them)
        session.setSettingsFolder(File(app.filesDir, "settings").absolutePath)
        // the fonts text layers can name: those imported (kept in the app's Fonts folder), then the
        // system's, read off the main thread (only their names; text in them drawn again after)
        // the system's movie decoder, its movies written beside the app's other passing files
        session.setVideoDecoder(io.github.artcraftandroid.tooncraft.video.VideoServices(), File(app.cacheDir, "videos").absolutePath)
        // how much memory was free at the start (large movies count twice when short of it)
        val memory = android.app.ActivityManager.MemoryInfo()
        app.getSystemService(android.app.ActivityManager::class.java)?.getMemoryInfo(memory)
        if (memory.availMem > 0) session.setDeviceMemory(memory.availMem.toULong())
        // the memory the project's pictures may be unpacked into: from the device's, what is free and the app's share
        tellMemory(memory)
        session.setFontFolder(File(app.filesDir, "Fonts").absolutePath)
        // the reader's languages: which of the system's fallback fonts draws characters a font lacks
        session.setLanguages(android.os.LocaleList.getDefault().toLanguageTags().split(",").filter { it.isNotBlank() })
        Thread {
            whileOpen { if (session.useSystemFonts() > 0u) main.post { changed() } }
        }.start()
        // the interface's colours: the theme those settings pick
        Look.follow(session)
        // the project open when the app last went away opens again (unless its open never showed:
        // then the projects screen says why)
        val last = library.reopen()
        library.reopenNotice()?.let { message = it }
        showingProjects = true
        if (last != null) open(last)
    }

    /**
     * Tells the core the device's memory as the system says it now ([memory]: read now when not given): all of
     * it, what is free and the most the system means the app to take (the pictures' budget is made from them).
     */
    fun tellMemory(memory: android.app.ActivityManager.MemoryInfo? = null) {
        val info = memory ?: android.app.ActivityManager.MemoryInfo().also {
            getApplication<Application>().getSystemService(android.app.ActivityManager::class.java)?.getMemoryInfo(it)
        }
        val app = Runtime.getRuntime().maxMemory().takeIf { it in 1 until Long.MAX_VALUE } ?: 0L
        session.setMemory(info.totalMem.coerceAtLeast(0).toULong(), info.availMem.coerceAtLeast(0).toULong(), app.toULong())
    }

    /**
     * Opens the project file at [path] in the editor, read on a thread of its own (the projects screen shows
     * "Opening" meanwhile): the editor comes on once it is open, or the projects screen says why it couldn't be.
     */
    fun open(path: String) {
        // (whether it fits is weighed against the memory free now)
        tellMemory()
        // (one just renamed: where it is once its file has followed)
        val started = opener.open(path, { session.openProject(library.renamedPath(it)) }) { e ->
            opening = false
            if (e == null) {
                showingProjects = false
                keptAside = session.keptAside()
                settleWhenShown()
            } else {
                // never the app taken down by a file: what went wrong is told and logged, and the
                // project isn't one to open again next time
                // (the core logs a file's failure itself, the file said by its kind alone)
                if (e !is FileException) io.github.artcraftandroid.tooncraft.RunLog.failed("opening a project", e)
                library.closed()
                message = "The project couldn't be opened: ${e.message ?: e.javaClass.simpleName}"
                showingProjects = true
            }
            changed()
        }
        if (started) {
            opening = true
            changed()
        }
    }

    /**
     * Tells the library once the opened project's first frame has been drawn: the next run may open it again.
     * Meanwhile, a canvas no GPU device can be made for is told.
     */
    private fun settleWhenShown() {
        val look = object : Runnable {
            override fun run() {
                if (showingProjects || opening) return
                lookForCanvasTrouble()
                if (session.projectShown()) library.settled() else main.postDelayed(this, 200)
            }
        }
        main.postDelayed(look, 200)
    }

    /** No GPU device could be made to draw the canvas: what the core says to tell, once a run of failures. */
    var canvasTrouble by mutableStateOf<io.github.artcraftandroid.tooncraft.core.CanvasTrouble?>(null)

    /** Takes what the core has to tell of a canvas it can't draw, if anything (the main thread). */
    fun lookForCanvasTrouble() {
        val told = session.canvasTrouble() ?: return
        canvasTrouble = told
        changed()
    }

    /** Leaving the editor waits on the project's save: the editor takes no input, and Projects asked for again does nothing more. */
    var leaving by mutableStateOf(false)
        private set

    /** That save has gone on long enough to say so (see the core's `leavingNotice`): its notice shows. */
    var leavingShown by mutableStateOf(false)
        private set

    private val leave = Leaving(
        run = { saver.execute(it) },
        post = { main.post(it) },
        later = { main.postDelayed(it, io.github.artcraftandroid.tooncraft.core.leavingNotice().afterMs.toLong()) },
        tell = { underWay, shown ->
            leaving = underWay
            leavingShown = shown
            changed()
        },
    )

    /**
     * The editor's project saved and let go of, then [then] on the saver's thread and [done] with
     * what it gave, the projects screen showing; the editor takes no input from here until then.
     * Never left with changes that couldn't be saved: the editor stays, and its alert offers to
     * leave without saving. The library is told at once, whatever the saver still does: an app
     * ended meanwhile starts on the projects screen, never in this project again.
     */
    private fun <T> leaveEditor(then: () -> T, done: (T) -> Unit) {
        val told = Thread({ library.leaving() }, "tooncraft-leaving").apply { start() }
        leave.start(
            close = {
                val saved = try {
                    asTheScreenWaits { session.closeProject() }
                    true
                } catch (e: FileException) {
                    Log.e(TAG, "saving the project", e)
                    saveFailed()
                    false
                }
                told.join()
                if (!saved) library.stays()
                saved
            },
            then = then,
        ) { result ->
            library.closed()
            showingProjects = true
            done(result)
        }
    }

    /** [work] on the saver's thread at the screen's priority rather than below it: something waits for it. */
    private fun <T> asTheScreenWaits(work: () -> T): T {
        val was = Process.getThreadPriority(Process.myTid())
        Process.setThreadPriority(Process.THREAD_PRIORITY_DEFAULT)
        try {
            return work()
        } finally {
            Process.setThreadPriority(was)
        }
    }

    /** Back to the projects screen, once the project is saved and let go of. */
    fun toProjects() {
        if (!leaving) leaveEditor({}) {}
    }

    /**
     * Leave Without Saving (the alert of a leave whose save failed): back to the projects screen, the
     * project left as it was last saved.
     */
    fun leaveUnsaved() {
        saver.execute {
            session.leaveUnsaved()
            main.post {
                library.closed()
                showingProjects = true
                changed()
            }
        }
    }

    /** The open project couldn't be saved: what the core says to tell, once a run of failures. */
    var saveTrouble by mutableStateOf<io.github.artcraftandroid.tooncraft.core.SaveTrouble?>(null)

    /** Work found beside the project as it opened that isn't in it: what the core says to tell, once. */
    var keptAside by mutableStateOf<io.github.artcraftandroid.tooncraft.core.KeptAside?>(null)

    /** That work made a project of its own, on a thread of its own (a big project takes a while), and what came of it told. */
    fun recoverAside() {
        Thread({
            whileOpen {
                val told = session.recoverAside()
                main.post {
                    keptAside = told
                    changed()
                }
            }
        }, "tooncraft-recover").start()
    }

    /** A save of the open project failed (on the saver's thread): the alert, if the core says to tell it. */
    private fun saveFailed() {
        io.github.artcraftandroid.tooncraft.DeviceWatch.storage(getApplication<android.app.Application>(), "as a save failed")
        val told = session.saveTrouble() ?: return
        main.post {
            saveTrouble = told
            changed()
        }
    }

    /**
     * Saves the project open back to its file (if it changed), on the saver's thread, as the app
     * leaves the front: at the screen's priority rather than below it (the system may end the app
     * soon after). Done once the file is written (or couldn't be): see [LeavingSave].
     */
    fun save(): java.util.concurrent.Future<*> = saver.submit {
        try {
            asTheScreenWaits { session.save() }
        } catch (e: FileException) {
            Log.e(TAG, "saving the project", e)
            saveFailed()
        }
    }

    /**
     * The system is short of memory ([level], as it says it). In front the core lets go at once of what it
     * keeps only to draw quicker. Out of sight the project is saved if it changed and the core lets go of all
     * it can make again, on the saver's thread (the undo history's pictures go to files, which takes a
     * while); the log then says what the app holds as the system counts it.
     */
    fun trimMemory(level: Int) {
        when (MemoryTrim.what(level)) {
            MemoryTrim.What.Told -> Unit
            MemoryTrim.What.InFront -> session.trimMemory(level.toUInt())
            MemoryTrim.What.OutOfSight -> saver.submit {
                try {
                    session.save()
                } catch (e: FileException) {
                    Log.e(TAG, "saving the project", e)
                    saveFailed()
                }
                session.trimMemory(level.toUInt())
                runCatching {
                    val counted = android.os.Debug.MemoryInfo().also { android.os.Debug.getMemoryInfo(it) }
                    val runtime = Runtime.getRuntime()
                    val line = MemoryTrim.line(
                        level, counted.memoryStats, runtime.totalMemory() - runtime.freeMemory(), runtime.maxMemory(),
                    )
                    io.github.artcraftandroid.tooncraft.core.logLine(
                        io.github.artcraftandroid.tooncraft.core.LogLevel.WARNING, "memory", line,
                    )
                }
            }
        }
    }

    /** Create in the New Project sheet: the project made and opened. */
    fun create(config: ProjectConfig) {
        try {
            open(library.create(config))
        } catch (e: FileException) {
            message = "The project couldn't be made: ${e.message}"
            changed()
        }
    }

    /** A new folder, named "Unnamed"; its id, to rename it at once. */
    fun addFolder(): String? = try {
        library.addFolder().also { changed() }
    } catch (e: FileException) {
        message = "The folder couldn't be made: ${e.message}"
        changed()
        null
    }

    /**
     * Names a project or folder: its new name shows at once, its file (a big project's takes a while to
     * write again) following on the files' thread; one that fails has its old name back, and that is told.
     */
    fun rename(id: String, name: String) {
        library.showRenamed(id, name)
        library.setSelecting(false)
        changed()
        fileThread.execute {
            val failed = runCatching { library.rename(id, name) }.exceptionOrNull()
            post { if (failed != null) message = "It couldn't be renamed: ${why("renaming", failed)}" }
        }
    }

    /**
     * Project file work under way (Duplicate, Delete, Export's copies), its sheet's title: the projects
     * screen takes no touches meanwhile and shows the sheet once it takes a moment.
     */
    var libraryWork by mutableStateOf<String?>(null)
        private set

    /** The thread project files are copied, deleted and copied out on: one job at a time, the screen never waiting for it. */
    private val fileThread: ExecutorService = Executors.newSingleThreadExecutor { job -> Thread(job, "tooncraft-files") }
    private val fileJobs = FileWork({ fileThread.execute(it) }, { main.post(it) })

    /** [work] run on the files' thread under [kind]'s sheet; [done] with what it returned, or what went wrong, back on this one. */
    private fun <T> onFiles(kind: LibraryWork, work: () -> T, done: (T?, Exception?) -> Unit) {
        val started = fileJobs.start(work) { result, e ->
            libraryWork = null
            done(result, e)
            changed()
        }
        if (started) libraryWork = libraryWorkTitle(kind)
    }

    /** Why file work failed, to tell: a file's own error as the core says it; anything else logged too. */
    private fun why(doing: String, e: Throwable): String {
        if (e !is FileException) io.github.artcraftandroid.tooncraft.RunLog.failed(doing, e)
        return e.message ?: e.javaClass.simpleName
    }

    fun duplicateSelected() {
        onFiles(LibraryWork.DUPLICATE, { library.duplicateSelected() }) { _, e ->
            if (e != null) message = "Not everything could be duplicated: ${why("duplicating", e)}"
        }
    }

    /** The delete alert's Delete: the items it named go for good. */
    fun deleteItems(ids: List<String>) {
        onFiles(LibraryWork.DELETE, { library.deleteItems(ids) }) { _, e ->
            if (e != null) message = "Not everything could be deleted: ${why("deleting", e)}"
        }
    }

    /** The picked files copied for the Import under way, let go of once it is over. */
    private var importCopies: List<ImportPath> = emptyList()

    /**
     * Import: the files the system's picker gave (or dropped on the screen: [dropped], those of the
     * kinds Import takes), copied where the core reads them and taken in under the progress sheet
     * as the core says (projects into the open folder, brushes and fonts to the app's own, a PSD a
     * new project at the top, opened when it was the only file); [done] once they are copied.
     */
    fun importFiles(context: Context, uris: List<Uri>, dropped: Boolean = false, done: () -> Unit = {}) {
        if (uris.isEmpty()) return done()
        val endings = projectsImportEndings()
        Thread {
            val kept = if (dropped) {
                uris.filter { endings.contains(displayName(context, it).substringAfterLast('.', "").lowercase()) }
            } else {
                uris
            }
            val files = copyPicked(context, kept)
            done()
            main.post {
                startImport(files)
                changed()
            }
        }.start()
    }

    /** The copied [files] taken in by the projects screen's Import, under its progress sheet. */
    private fun startImport(files: List<ImportPath>) {
        if (files.isEmpty()) return
        if (library.startImport(session, files)) {
            importCopies = importCopies + files
        } else {
            files.forEach { File(it.path).delete() }
        }
    }

    /**
     * What the projects screen's Import did, once it is over: the first file it couldn't take (or
     * a note) told, the PSD's new project opened when the core says, the one project file picked
     * scrolled into sight, the copies let go of.
     */
    fun imported(report: ProjectsImportReport) {
        val copies = importCopies
        importCopies = emptyList()
        Thread { copies.forEach { File(it.path).delete() } }.start()
        report.message?.let { if (message == null) message = it }
        report.open?.let { open(it) }
        showItem = report.show
        changed()
    }

    /**
     * A file another app opened with this one or shared to it (a project, PSD, brush, brush
     * collection, palette, another app's brush file or font): taken in as the projects screen's
     * Import takes one picked file (under its progress sheet), the editor's project saved and let go
     * of first, and a PSD's new project opened. Not a file this app shared out itself (a share
     * sheet that offered the app as a target despite [ShareSheet]): that came back as a copy of
     * what was being exported.
     */
    fun openShared(context: Context, uri: Uri) {
        if (ShareSheet.handedOut(context, uri)) {
            io.github.artcraftandroid.tooncraft.core.logLine(
                io.github.artcraftandroid.tooncraft.core.LogLevel.WARNING, "share", "a file the app shared out came back to it: not taken in",
            )
            message = "Nothing was added: ${displayName(context, uri)} was shared from this app. To keep it, share it to Files or another app."
            changed()
            return
        }
        val copied = { copyPicked(context, listOf(uri)) }
        val take = { files: List<ImportPath> ->
            if (files.isEmpty()) message = "${displayName(context, uri)} couldn't be imported: it couldn't be read"
            startImport(files)
            changed()
        }
        if (!showingProjects) {
            // (copied while the editor still takes no input: its project is let go of by then, and a
            // big file takes a while)
            leaveEditor(copied) { files ->
                // the next project opens on its canvas (on the page only while an export is under way there)
                if (!export.underWay) exporting = false
                take(files)
            }
        } else {
            saver.execute {
                val files = copied()
                main.post { take(files) }
            }
        }
    }

    /** The name a picked or shared file goes by. */
    private fun displayName(context: Context, uri: Uri): String =
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        } ?: uri.lastPathSegment ?: uri.toString()

    /** Export: the checked projects handed to the system's share sheet (copied for it off this thread). */
    fun exportSelected(context: Context) {
        onFiles(LibraryWork.EXPORT, { copyOut(context, library.exportSelected()) }) { out, e -> share(context, out, e) }
    }

    /** The damaged project popover's Export (its alert answered OK): its file as it is, shared. */
    fun exportDamaged(context: Context, id: String) {
        onFiles(LibraryWork.EXPORT, { copyOut(context, listOfNotNull(library.exportDamaged(id))) }) { out, e ->
            share(context, out, e)
        }
    }

    /** Project files copied for the share sheet: the copies' addresses, and the first that couldn't be copied, told. */
    private class CopiedOut(val uris: ArrayList<Uri>, val failed: String?)

    /** Project [files] copied where the share sheet hands them out (on the files' thread). */
    private fun copyOut(context: Context, files: List<io.github.artcraftandroid.tooncraft.core.ExportFile>): CopiedOut {
        val uris = ArrayList<Uri>()
        if (files.isEmpty()) return CopiedOut(uris, null)
        val dir = File(context.cacheDir, "export").apply {
            // (not the folder of an export still under way)
            if (!export.underWay) deleteRecursively()
            mkdirs()
        }
        var failed: String? = null
        for (f in files) {
            val copy = File(dir, f.fileName)
            try {
                // (the core's copy: the changes a big project keeps beside its file go into it)
                io.github.artcraftandroid.tooncraft.core.copyProject(f.path, copy.path)
                uris.add(FileProvider.getUriForFile(context, context.packageName + ".files", copy))
            } catch (e: Exception) {
                io.github.artcraftandroid.tooncraft.RunLog.failed("exporting a file", e)
                if (failed == null) failed = "${f.fileName} couldn't be exported: ${e.message}"
            }
        }
        return CopiedOut(uris, failed)
    }

    /** The copies [out] handed to the system's share sheet (on this thread); what went wrong told. */
    private fun share(context: Context, out: CopiedOut?, e: Exception?) {
        if (e != null) {
            message = "It couldn't be exported: ${why("exporting", e)}"
            return
        }
        val copied = out ?: return
        copied.failed?.let { message = it }
        val uris = copied.uris
        if (uris.isEmpty()) return
        val send = if (uris.size == 1) {
            Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, uris[0])
        } else {
            Intent(Intent.ACTION_SEND_MULTIPLE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, uris)
        }
        send.type = "application/octet-stream"
        send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        context.startActivity(ShareSheet.of(context, send))
    }

    override fun onCleared() {
        // first of all: a plugin told to stop may wake the interface once more
        main.close()
        plugins.stopAll()
        pauseAutosave()
        if (export.cancel()) session.exportCancel()
        session.detachWindow()
        // (a save still waiting its turn is made first, a project's new name written)
        closeAfter(saver, listOf(openThread, fileThread)) {
            session.close()
            library.close()
        }
    }

    private companion object {
        const val TAG = "ToonCraft"
        const val EXPORT_FILE = "file"
    }
}
