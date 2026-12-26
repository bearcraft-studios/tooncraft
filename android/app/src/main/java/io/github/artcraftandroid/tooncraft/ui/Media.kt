package io.github.artcraftandroid.tooncraft.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.platform.LocalContext
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.ImportFor
import io.github.artcraftandroid.tooncraft.core.ImportPath
import io.github.artcraftandroid.tooncraft.core.ProgressSheet
import io.github.artcraftandroid.tooncraft.core.RowAddItem
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.imageAddText
import io.github.artcraftandroid.tooncraft.core.libraryImportEndings
import io.github.artcraftandroid.tooncraft.core.videoImportTypes
import java.io.File

/**
 * Media on the editor: Add Layer's Video (the system's picker, the movie copied where the decoder
 * reads it), Image (the Import Image alert, then Photos or Files) and Image Sequence (several
 * pictures), and what went wrong. What any of it means is the core's.
 */
@Composable
fun MediaLayer(s: Session, vm: CanvasViewModel, w: Float, h: Float, adding: RowAddItem?, onDone: () -> Unit) {
    val context = LocalContext.current
    var message by remember { mutableStateOf<Pair<String, String>?>(null) }
    var imageAlert by remember { mutableStateOf(false) }
    val failed = { title: String, text: String -> message = title to text }
    // the movie copied where the decoder reads it, then taken in under the progress sheet
    val video = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        Thread {
            vm.whileOpen {
                s.startImport(ImportFor.VIDEO, copyPicked(context, listOf(uri)))
                vm.changed()
            }
        }.start()
    }
    val takeImage = { uri: android.net.Uri? ->
        if (uri != null) {
            Thread {
                // (a picked file may be gone, out of reach or too big by the time it is read: told
                // like any picture that can't be read, never the app taken down from this thread)
                val bytes = readOrNone({ context.contentResolver.openInputStream(uri) }) {
                    io.github.artcraftandroid.tooncraft.RunLog.failed("reading a picked picture", it)
                }
                val name = runCatching { displayName(context, uri) }.getOrDefault("Image")
                vm.whileOpen {
                    if (bytes == null || !s.importImage(name, bytes)) {
                        failed("Import Failed", "The picture couldn't be read.")
                    }
                    vm.changed()
                }
            }.start()
        }
    }
    val photo = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { takeImage(it) }
    val file = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { takeImage(it) }
    val sequence = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        Thread {
            vm.whileOpen {
                s.startImport(ImportFor.IMAGE_SEQUENCE, copyPicked(context, uris))
                vm.changed()
            }
        }.start()
    }
    LaunchedEffect(adding) {
        when (adding) {
            RowAddItem.VIDEO -> video.launch(videoImportTypes().toTypedArray())
            RowAddItem.IMAGE -> imageAlert = true
            RowAddItem.IMAGE_SEQUENCE -> sequence.launch(arrayOf("image/*"))
            else -> {}
        }
        if (adding != null) onDone()
    }
    if (imageAlert) {
        val text = imageAddText()
        Alert(w, h, text.getOrElse(0) { "" }, "", text.drop(1).map { it to false }) { i ->
            imageAlert = false
            when (i) {
                0 -> photo.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                1 -> file.launch(arrayOf("image/*"))
            }
        }
    }
    message?.let { (title, text) -> Alert(w, h, title, text, listOf("OK" to false)) { message = null } }
}

/**
 * The bytes of the stream [open] gives, read to its end. None when it gives none, when it can't be
 * opened or read whole (a file another app holds may be gone or out of reach: offline, its
 * permission over) or when it is too big for the memory the app may take; [told] hears why.
 */
internal fun readOrNone(open: () -> java.io.InputStream?, told: (Throwable) -> Unit = {}): ByteArray? = try {
    open()?.use { it.readBytes() }
} catch (e: Exception) {
    told(e)
    null
} catch (e: OutOfMemoryError) {
    told(e)
    null
}

/** Where picked files are copied for an import, emptied once each import is over. */
private fun importFolder(context: android.content.Context) = File(context.cacheDir, "import")

/**
 * The files at [uris] copied into the app's own passing files, where the core reads them, each with
 * its name (one that couldn't be copied is left out). Off the main thread.
 */
fun copyPicked(context: android.content.Context, uris: List<android.net.Uri>): List<ImportPath> {
    val dir = importFolder(context).apply { mkdirs() }
    return uris.mapIndexedNotNull { i, uri ->
        try {
            val name = displayName(context, uri)
            val copy = File(dir, "${System.nanoTime()}-$i." + name.substringAfterLast('.', "bin"))
            context.contentResolver.openInputStream(uri)?.use { input -> copy.outputStream().use { input.copyTo(it) } }
                ?: return@mapIndexedNotNull null
            ImportPath(name, copy.absolutePath)
        } catch (e: Exception) {
            io.github.artcraftandroid.tooncraft.RunLog.failed("copying a picked file", e)
            null
        }
    }
}

/**
 * Files dragged in from another app and dropped on the editor (the Library open or not): those the
 * Library takes in, by their endings, copied and taken in as its Import from Files takes the files
 * picked, under the progress sheet ([ImportLayer] tells what couldn't be). [done] once they are
 * copied (the drop's permissions let go).
 */
fun importDropped(context: android.content.Context, s: Session, vm: CanvasViewModel, uris: List<android.net.Uri>, done: () -> Unit) {
    val endings = libraryImportEndings(false)
    Thread {
        val kept = uris.filter { endings.contains(displayName(context, it).substringAfterLast('.', "").lowercase()) }
        val files = copyPicked(context, kept)
        done()
        vm.post { if (files.isNotEmpty() && !s.importing()) s.startImport(ImportFor.LIBRARY, files) }
    }.start()
}

/**
 * The progress sheet while an import runs (over everything, Cancel stopping it), then what it did:
 * the first file it couldn't take told, the Library closed when it says so ([onCloseLibrary]), the
 * copied files let go.
 */
@Composable
fun ImportLayer(s: Session, vm: CanvasViewModel, w: Float, h: Float, onCloseLibrary: () -> Unit) {
    val context = LocalContext.current.applicationContext
    var sheet by remember { mutableStateOf<ProgressSheet?>(null) }
    var message by remember { mutableStateOf<Pair<String, String>?>(null) }
    val importing = remember(vm.version) { s.importing() }
    LaunchedEffect(importing) {
        while (s.importing()) {
            sheet = s.progressSheet()
            val report = s.importDone()
            if (report != null) {
                report.failed.firstOrNull()?.let { message = "Import Failed" to it }
                    ?: report.notes.firstOrNull()?.let { message = "Imported" to it }
                if (report.closeLibrary) onCloseLibrary()
                Thread { importFolder(context).listFiles()?.forEach { it.delete() } }.start()
                vm.changed()
                break
            }
            kotlinx.coroutines.delay(16)
        }
        sheet = null
    }
    sheet?.let { p -> ProgressOverlay(w, h, p.title, p.fraction, if (p.cancellable) ({ s.cancelImport() }) else null) }
    message?.let { (title, m) -> Alert(w, h, title, m, listOf("OK" to false)) { message = null } }
}

/** A video row's one cell from [x0] to [x1] (pixels) at the row whose top is [y], [row] tall, [d]
 * pixels a dp: the cell's [ground] with a film's perforations ([glyph] at 40 %) along its edges every
 * 10 dp. */
fun DrawScope.videoCell(x0: Float, x1: Float, y: Float, row: Float, radius: Float, d: Float, ground: Color, glyph: Color) {
    drawRoundRect(ground, Offset(x0, y), Size(x1 - x0, row), CornerRadius(radius))
    val hole = glyph.copy(alpha = 0.4f)
    var x = x0 + 3 * d
    while (x + 4 * d < x1) {
        for (top in listOf(y + 3 * d, y + row - 7 * d)) {
            drawRoundRect(hole, Offset(x, top), Size(4 * d, 4 * d), CornerRadius(d))
        }
        x += 10 * d
    }
}
