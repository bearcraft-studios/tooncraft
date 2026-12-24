package io.github.artcraftandroid.tooncraft

import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.LayoutDirection
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.canvas.LeavingSave
import io.github.artcraftandroid.tooncraft.canvas.isPenButtonKey
import io.github.artcraftandroid.tooncraft.core.LogLevel
import io.github.artcraftandroid.tooncraft.core.PenButtonSource
import io.github.artcraftandroid.tooncraft.core.Shortcut
import io.github.artcraftandroid.tooncraft.core.logAppClosed
import io.github.artcraftandroid.tooncraft.core.logAppInBackground
import io.github.artcraftandroid.tooncraft.core.logAppReopened
import io.github.artcraftandroid.tooncraft.core.logDevice
import io.github.artcraftandroid.tooncraft.core.logLine
import io.github.artcraftandroid.tooncraft.core.setLogFolder
import io.github.artcraftandroid.tooncraft.ui.EditorScreen
import io.github.artcraftandroid.tooncraft.ui.InterfaceSized
import io.github.artcraftandroid.tooncraft.ui.LocalTypingWatch
import io.github.artcraftandroid.tooncraft.ui.Look
import io.github.artcraftandroid.tooncraft.ui.ProjectsScreen
import io.github.artcraftandroid.tooncraft.ui.TypingWatch

/**
 * The app's two screens, the projects and the editor: a thin Compose shell over the core's library
 * and session (crates/core, through UniFFI). What happens is the core's; this draws what it says
 * and hands it the input.
 */
class MainActivity : ComponentActivity() {
    private val vm: CanvasViewModel by viewModels()

    // a folder a plugin asked for (files.pick_folder): the system's folder picker, its answer back to the model
    private val pluginFolderPicker = registerForActivityResult(androidx.activity.result.contract.ActivityResultContracts.OpenDocumentTree()) { tree ->
        vm.pluginFolderPicked(tree)
    }
    private val pluginFolderOpener: () -> Boolean = {
        runCatching { pluginFolderPicker.launch(null) }.onFailure { android.util.Log.w("ToonCraft", "opening the folder picker for a plugin", it) }.isSuccess
    }

    // a file a plugin asked for (files.pick): the system's file picker, its answer back to the model
    private val pluginFilePicker = registerForActivityResult(androidx.activity.result.contract.ActivityResultContracts.OpenDocument()) { file ->
        vm.pluginFilePicked(file)
    }
    private val pluginFileOpener: (List<String>) -> Boolean = { accept ->
        runCatching { pluginFilePicker.launch(accept.toTypedArray()) }.onFailure { android.util.Log.w("ToonCraft", "opening the file picker for a plugin", it) }.isSuccess
    }

    // where an export is saved: the system's picker, its answer back to the model. The activity's own, so
    // that it comes even when the system ended the app behind the picker
    private val exportPlacePicker = registerForActivityResult(androidx.activity.result.contract.ActivityResultContracts.CreateDocument("*/*")) { place ->
        vm.exportPlacePicked(place)
    }
    private val exportPlaceOpener: (String) -> Boolean = { name ->
        runCatching { exportPlacePicker.launch(name) }.onFailure { android.util.Log.w("ToonCraft", "opening the picker for an export", it) }.isSuccess
    }

    /** In front: the core's clock saves the project every 30 seconds (if it changed). */
    override fun onResume() {
        super.onResume()
        vm.resumeAutosave()
        // safe mode's note: plugins running in front
        vm.plugins.setForeground(true)
        clipboard?.addPrimaryClipChangedListener(clipChanged)
    }

    /** In front with the focus (the system lets only then read the clipboard): a picture another app copied is what Paste takes. */
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) vm.lookAtClipboard()
    }

    private val clipboard get() = getSystemService(android.content.ClipboardManager::class.java)
    private val clipChanged = android.content.ClipboardManager.OnPrimaryClipChangedListener { vm.lookAtClipboard() }

    /**
     * No longer in front (the recent apps, another app, the screen off): the project is saved (the
     * system may end the app any time after) and the clock stops until the app is in front again.
     */
    override fun onPause() {
        super.onPause()
        // a pen button's release missed while away isn't waited for
        vm.penButtons(PenButtonSource.KEY, false)
        clipboard?.removePrimaryClipChangedListener(clipChanged)
        vm.pauseAutosave()
        vm.save()
    }

    /** In sight: the app's thread is watched (a freeze goes in the log with where it was). */
    override fun onStart() {
        super.onStart()
        MainThreadWatch.start()
    }

    /**
     * Going to the background saves anything changed since (nothing, as a rule), and waits for the save
     * begun as the app left the front; the log says the run's worst moments so far (the system may end
     * the app any time after).
     */
    override fun onStop() {
        super.onStop()
        MainThreadWatch.stop()
        vm.plugins.setForeground(false)
        val saving = vm.save()
        // waited for (a few seconds at most; not as the screen turns): until it is written the app
        // isn't one the system stops or ends in the background, so what was drawn last is kept
        if (!isChangingConfigurations && !LeavingSave.waitAtMost(saving)) {
            logLine(LogLevel.WARNING, "save", "the save as the app went to the background still ran after ${LeavingSave.WAIT_MS} ms")
        }
        runCatching { logAppInBackground() }
    }

    /**
     * The system is short of memory: said in the log with what it has left (a log sent after the system
     * closed the app then says why), and from Running Low on (or once the app is out of sight, all newer
     * systems tell) the core lets go of what it keeps only to draw quicker. Out of sight it lets go of all it
     * can make again, the project saved first: the system ends the apps in the background that hold the most.
     */
    @Suppress("DEPRECATION")
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        val memory = android.app.ActivityManager.MemoryInfo()
        getSystemService(android.app.ActivityManager::class.java)?.getMemoryInfo(memory)
        val left = "%.2f GB available%s".format(java.util.Locale.ROOT, memory.availMem / 1e9, if (memory.lowMemory) ", low" else "")
        // the pictures' budget follows what is free now
        vm.tellMemory(memory)
        if (level >= android.content.ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW) {
            logLine(LogLevel.WARNING, "memory", "trim level $level, $left")
            // (out of sight: the project saved first if it changed, then all that can be made again let go of)
            vm.trimMemory(level)
        } else {
            logLine(LogLevel.INFO, "memory", "trim level $level, $left")
        }
    }

    /** A press anywhere begins an undo step of its own: a slider let go and dragged again makes two. */
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN && !vm.showingProjects) vm.session.pressBegins()
        return super.dispatchTouchEvent(event)
    }

    /** A pen's side button sent as a key, let go (see [onKeyDown]). */
    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean {
        if (!isPenButtonKey(keyCode)) return super.onKeyUp(keyCode, event)
        vm.penButtons(PenButtonSource.KEY, false)
        return !vm.showingProjects || super.onKeyUp(keyCode, event)
    }

    /**
     * A hardware keyboard's keys go to the core's shortcuts; on the projects screen only the interface
     * size keys (and the zoom keys, sizing the interface there). A pen's side button sent as a key
     * presses it as on the canvas.
     */
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (vm.exporting) return super.onKeyDown(keyCode, event)
        // a pen's side button sent as a key (some pens, Android 14 on): as its press on the canvas
        if (isPenButtonKey(keyCode)) {
            if (vm.showingProjects) return super.onKeyDown(keyCode, event)
            if (event.repeatCount == 0) vm.penButtons(PenButtonSource.KEY, true)
            return true
        }
        val name = when (keyCode) {
            in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z -> ('a' + (keyCode - KeyEvent.KEYCODE_A)).toString()
            in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 -> ('0' + (keyCode - KeyEvent.KEYCODE_0)).toString()
            KeyEvent.KEYCODE_COMMA -> ","
            KeyEvent.KEYCODE_PERIOD -> "."
            KeyEvent.KEYCODE_LEFT_BRACKET -> "["
            KeyEvent.KEYCODE_RIGHT_BRACKET -> "]"
            KeyEvent.KEYCODE_SPACE -> "space"
            KeyEvent.KEYCODE_DEL, KeyEvent.KEYCODE_FORWARD_DEL -> "delete"
            KeyEvent.KEYCODE_ESCAPE -> "escape"
            KeyEvent.KEYCODE_DPAD_LEFT -> "left"
            KeyEvent.KEYCODE_DPAD_RIGHT -> "right"
            KeyEvent.KEYCODE_DPAD_UP -> "up"
            KeyEvent.KEYCODE_DPAD_DOWN -> "down"
            KeyEvent.KEYCODE_MINUS -> "-"
            KeyEvent.KEYCODE_EQUALS -> "="
            KeyEvent.KEYCODE_PLUS -> "+"
            else -> return super.onKeyDown(keyCode, event)
        }
        val command = event.isCtrlPressed || event.isMetaPressed
        if (vm.showingProjects) {
            if (event.repeatCount > 0 || vm.session.projectsKey(name, command, event.isShiftPressed, event.isAltPressed) == null) {
                return super.onKeyDown(keyCode, event)
            }
            vm.changed()
            return true
        }
        if (event.repeatCount > 0) return true
        // over Settings, keys only go to a shortcut waiting for them
        if (vm.settingsTab != null && vm.session.settingsRecording() == null) return super.onKeyDown(keyCode, event)
        val recording = vm.session.settingsRecording() != null
        val shortcut = vm.session.key(name, command, event.isShiftPressed, event.isAltPressed)
        if (shortcut == null) {
            // the keys recorded (or refused: the sheet shows why)
            if (recording) {
                vm.changed()
                return true
            }
            return super.onKeyDown(keyCode, event)
        }
        // the editor's own: its pages, its panels, the colour picker, the menu on top
        vm.interfaceShortcut(shortcut)
        vm.changed()
        return true
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        startLog()
        enableEdgeToEdge(SystemBarStyle.dark(Color.TRANSPARENT), SystemBarStyle.dark(Color.TRANSPARENT))
        super.onCreate(savedInstanceState)
        Look.loadFonts(assets)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) window.isNavigationBarContrastEnforced = false
        hideSystemBars()
        val model = vm
        if (savedInstanceState == null) openShared(intent)
        // laid out left to right in every language: a right-to-left one would mirror the bars; at
        // the interface's size (Settings › Appearance › Interface Size)
        // a frame of the interface that took long goes in the log with where its time went; the
        // tablet's heat, battery saver, input devices, display and free space as they change
        FrameWatch.watch(window) { ms, parts -> model.session.noteInterfaceFrame(ms, parts) }
        DeviceWatch.start(this)
        model.openPluginFilePicker = pluginFileOpener
        model.openPluginFolderPicker = pluginFolderOpener
        model.openExportPlacePicker = exportPlaceOpener
        setContent {
            // the one-line field holding the keyboard, its typing ended by a press outside it
            val typing = remember { TypingWatch() }
            CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr, LocalTypingWatch provides typing) {
                InterfaceSized(model) {
                    if (model.showingProjects) ProjectsScreen(model) else EditorScreen(model)
                }
            }
        }
    }

    /**
     * The log in a file as well (in the app's folder the system lets a computer see over USB, else its own),
     * opening with the device ([RunLog.device]); a crash nothing caught goes into it; how the system says
     * the last runs ended follows. Once a run (a screen made again in the same run says so).
     */
    private fun startLog() {
        if (logStarted) {
            if (logClosed) logAppReopened()
            logClosed = false
            return
        }
        logStarted = true
        setLogFolder((getExternalFilesDir(null) ?: filesDir).absolutePath)
        RunLog.catchCrashes()
        runCatching { logDevice(RunLog.device(this)) }.onFailure { logLine(LogLevel.WARNING, "device", "$it") }
        RunLog.tellLastRuns(applicationContext)
    }

    /** The app closes (not the screen made again for a change): the log's last line says so. */
    override fun onDestroy() {
        if (vm.openPluginFilePicker === pluginFileOpener) vm.openPluginFilePicker = null
        if (vm.openPluginFolderPicker === pluginFolderOpener) vm.openPluginFolderPicker = null
        if (vm.openExportPlacePicker === exportPlaceOpener) vm.openExportPlacePicker = null
        FrameWatch.stop(window)
        DeviceWatch.stop(this)
        if (isFinishing && logStarted) {
            logAppClosed()
            logClosed = true
        }
        super.onDestroy()
    }

    private companion object {
        /** The log has begun in this run, and its last line says the app closed. */
        var logStarted = false
        var logClosed = false
    }

    /** Opened again with a file (the app was already running): it is taken in as at a start. */
    /** Turned, resized or moved between windows: the log is told of the display as it is now. */
    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        window.decorView.post { DeviceWatch.display(this) }
    }

    override fun onMultiWindowModeChanged(isInMultiWindowMode: Boolean, newConfig: android.content.res.Configuration) {
        super.onMultiWindowModeChanged(isInMultiWindowMode, newConfig)
        window.decorView.post { DeviceWatch.display(this) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        openShared(intent)
    }

    /** A file another app opened with this one or shared to it (a project, PSD, brush, brush
     *  collection, palette, another app's brush file or font), taken in as the projects screen
     *  takes one picked. */
    private fun openShared(intent: Intent?) {
        val uri: Uri = when (intent?.action) {
            Intent.ACTION_VIEW -> intent.data
            Intent.ACTION_SEND -> if (Build.VERSION.SDK_INT >= 33) {
                intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
            } else {
                @Suppress("DEPRECATION")
                intent.getParcelableExtra(Intent.EXTRA_STREAM)
            }
            else -> null
        } ?: return
        vm.openShared(this, uri)
    }

    /** The canvas uses the whole screen; the system's bars come back with a swipe from the edge. */
    private fun hideSystemBars() {
        WindowCompat.getInsetsController(window, window.decorView).apply {
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            hide(WindowInsetsCompat.Type.systemBars())
        }
    }
}
