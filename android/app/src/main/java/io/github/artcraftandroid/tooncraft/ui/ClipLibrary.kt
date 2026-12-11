package io.github.artcraftandroid.tooncraft.ui

import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.inset
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.ClipAction
import io.github.artcraftandroid.tooncraft.core.ClipAddItem
import io.github.artcraftandroid.tooncraft.core.ClipLibraryItem
import io.github.artcraftandroid.tooncraft.core.ClipLibraryView
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.ImportFile
import io.github.artcraftandroid.tooncraft.core.ImportFor
import io.github.artcraftandroid.tooncraft.core.ImportPath
import io.github.artcraftandroid.tooncraft.core.LibraryDropTarget
import io.github.artcraftandroid.tooncraft.core.LibraryItemKind
import io.github.artcraftandroid.tooncraft.core.LibraryTab
import io.github.artcraftandroid.tooncraft.core.MadePicture
import io.github.artcraftandroid.tooncraft.core.PictureKey
import io.github.artcraftandroid.tooncraft.core.keptPictures
import io.github.artcraftandroid.tooncraft.core.ProjectConfig
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.SortOrder
import io.github.artcraftandroid.tooncraft.core.ViewMode
import io.github.artcraftandroid.tooncraft.core.clipActionLabel
import io.github.artcraftandroid.tooncraft.core.clipAddLabel
import io.github.artcraftandroid.tooncraft.core.clipAddMenu
import io.github.artcraftandroid.tooncraft.core.descriptionFrame
import io.github.artcraftandroid.tooncraft.core.gridLayout
import io.github.artcraftandroid.tooncraft.core.librarySizes
import io.github.artcraftandroid.tooncraft.core.librarySorts
import io.github.artcraftandroid.tooncraft.core.libraryTabLabel
import io.github.artcraftandroid.tooncraft.core.libraryImportTypes
import io.github.artcraftandroid.tooncraft.core.libraryTabs
import io.github.artcraftandroid.tooncraft.core.sheetTabs
import io.github.artcraftandroid.tooncraft.core.newFolderName
import io.github.artcraftandroid.tooncraft.core.selectBarLayout
import io.github.artcraftandroid.tooncraft.core.thumbFrame
import java.nio.ByteBuffer
import kotlinx.coroutines.delay

/** The Library's popovers. */
private enum class ClipPop { VIEW, ADD }

/**
 * The clips' pictures. The core makes them away from this thread (a big rig's takes long): a cell
 * on the screen lacking its picture (or showing an older one) asks for it and shows what it had
 * meanwhile; [keep] takes those made. Kept by clip, the least recently drawn let go past the
 * core's bound.
 */
private class ClipThumbs {
    /** Moves on as pictures come: the cells read it, so they draw again. */
    var arrived by mutableIntStateOf(0)

    private val kept = object : LinkedHashMap<ULong, Triple<ULong, Pair<Int, Int>, ImageBitmap?>>(64, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<ULong, Triple<ULong, Pair<Int, Int>, ImageBitmap?>>) =
            size > keptPictures().toInt()
    }

    /** Clip [item]'s picture as kept; asked for when [shown] (on the screen) and missing or old. */
    fun get(s: Session, item: ClipLibraryItem, w: Int, h: Int, shown: Boolean): ImageBitmap? {
        if (arrived < 0) return null
        val had = kept[item.id]
        val size = w.coerceAtLeast(1) to h.coerceAtLeast(1)
        if (shown && (had == null || had.first != item.version || had.second != size)) {
            s.wantPicture(PictureKey.Clip(item.id, size.first.toUInt(), size.second.toUInt()), item.version)
        }
        return had?.third
    }

    /** Keeps the pictures the core made. */
    fun keep(made: List<MadePicture>) {
        if (made.isEmpty()) return
        for (m in made) {
            val key = m.key as? PictureKey.Clip ?: continue
            val image = m.picture?.let { t ->
                val bitmap = Bitmap.createBitmap(t.width.toInt(), t.height.toInt(), Bitmap.Config.ARGB_8888)
                bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(t.pixels))
                bitmap.asImageBitmap()
            }
            kept[key.clip] = Triple(m.version, key.width.toInt() to key.height.toInt(), image)
        }
        arrived++
    }
}

private val quiet = MutableInteractionSource()

/**
 * Where the Library's "+" › Import from Photos ([photos]) and Import from Files get their files: the
 * system's photo picker and document picker, or, through [LocalLibraryPicker], what a test hands in.
 * [done] gets the files picked, copied where the core reads them (off the main thread).
 */
fun interface LibraryPicker {
    fun launch(photos: Boolean, done: (List<ImportPath>) -> Unit)
}

/** A picker in place of the system's (for tests); none: the system's. */
val LocalLibraryPicker = staticCompositionLocalOf<LibraryPicker?> { null }

/** The files at [uris], each with its name; a line for each that couldn't be read. */
internal fun readPicked(context: Context, uris: List<Uri>): Pair<List<ImportFile>, List<String>> {
    val resolver = context.contentResolver
    val files = ArrayList<ImportFile>()
    val failed = ArrayList<String>()
    for (uri in uris) {
        val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0) else null
        } ?: uri.lastPathSegment ?: uri.toString()
        try {
            val bytes = resolver.openInputStream(uri)?.use { it.readBytes() } ?: error("no data")
            files.add(ImportFile(name, bytes))
        } catch (e: Exception) {
            io.github.artcraftandroid.tooncraft.RunLog.failed("reading a picked file", e)
            failed.add("$name: ${e.message}")
        }
    }
    return files to failed
}

/**
 * Where files picked go: to the call that launched the picker, or to [orphan] when it is gone (the screen
 * was made again while the picker was up: turned, or the app ended behind the picker and started again).
 */
class PickedFor(private val orphan: () -> (List<ImportPath>) -> Unit) {
    private var waiting: ((List<ImportPath>) -> Unit)? = null

    /** The picker is up for [done]. */
    fun launched(done: (List<ImportPath>) -> Unit) {
        waiting = done
    }

    /** Who takes the files picked now (once). */
    fun take(): (List<ImportPath>) -> Unit = (waiting ?: orphan()).also { waiting = null }
}

/** The files the Library's pickers picked taken in under the progress sheet ([ImportLayer] tells what couldn't be). */
fun takeLibraryFiles(s: Session, vm: CanvasViewModel, files: List<ImportPath>) {
    if (files.isNotEmpty()) s.startImport(ImportFor.LIBRARY, files)
    Handler(Looper.getMainLooper()).post { vm.changed() }
}

/**
 * The system's pickers: the photo picker (pictures and movies, several) and the document picker (anything,
 * several). Kept by the editor whether the Library is open or not, so that files picked while the screen was
 * made again still come in: to [orphan] then (the Library's own import).
 */
@Composable
fun rememberSystemLibraryPicker(orphan: (List<ImportPath>) -> Unit): LibraryPicker {
    val context = LocalContext.current.applicationContext
    val lost by rememberUpdatedState(orphan)
    val pending = remember { PickedFor { lost } }
    val deliver = { uris: List<Uri> ->
        val done = pending.take()
        if (uris.isNotEmpty()) {
            Thread { done(copyPicked(context, uris)) }.start()
        }
    }
    val photos = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia()) { deliver(it) }
    val files = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { deliver(it) }
    return remember(photos, files) {
        LibraryPicker { isPhotos, done ->
            pending.launched(done)
            if (isPhotos) {
                photos.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo))
            } else {
                files.launch(libraryImportTypes(false).toTypedArray())
            }
        }
    }
}

/**
 * The Library sheet over the editor: the header (Select, the view mode, add folder, "+"), the title
 * (or the open folder's name with its back chevron), the tabs, the search field, the folders and
 * clips as a grid or a list, cells held and dragged into folders, select mode with its bar, the view
 * popover, the "+" menu and the New Animation Clip sheet. What each does, and the sizes, are the
 * core's (`editor::clip_library`, `clips_api`, the projects screen's `projects`).
 */
@Composable
fun ClipLibrarySheet(s: Session, vm: CanvasViewModel, w: Float, h: Float, system: LibraryPicker, onClose: () -> Unit) {
    val k = Look.projects
    val z = Projects.sizes
    val lz = remember { librarySizes() }
    val view = remember(vm.version) { s.clipLibrary() }
    val thumbs = remember { ClipThumbs() }
    // the pictures the core makes, taken as they come
    LaunchedEffect(s) {
        while (true) {
            thumbs.keep(s.takeClipPictures())
            delay(if (s.clipPicturesPending()) 16L else 100L)
        }
    }
    var pull by remember { mutableFloatStateOf(0f) }
    var popover by remember { mutableStateOf<ClipPop?>(null) }
    var form by remember { mutableStateOf<ProjectConfig?>(null) }
    var renaming by remember { mutableStateOf<Pair<ULong, String>?>(null) }
    val scroll = rememberScrollState()
    // a drag of cells: where the pointer is (in units on the screen) and what is under it
    var dragAt by remember { mutableStateOf<Offset?>(null) }
    var dragTarget by remember { mutableStateOf<LibraryDropTarget>(LibraryDropTarget.Outside) }
    val picker = LocalLibraryPicker.current ?: system
    val main = remember { Handler(Looper.getMainLooper()) }
    // the files picked taken in under the progress sheet (ImportLayer tells what couldn't be)
    val startImport = { photos: Boolean -> picker.launch(photos) { files -> takeLibraryFiles(s, vm, files) } }
    BackHandler {
        s.noteBack("Back")
        when {
            form != null -> form = null
            popover != null -> popover = null
            else -> onClose()
        }
    }
    val blocked = form != null || popover != null
    val top = lz.sheetTop + pull.coerceAtLeast(0f)
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = Look.theme.dim.toFloat() / 255f)).blockTouches())
    Box(
        Modifier.offset(0.dp, top.dp).size(w.dp, (h - top).coerceAtLeast(0f).dp)
            .background(rgb(k.background), RoundedCornerShape(topStart = lz.sheetRadius.dp, topEnd = lz.sheetRadius.dp)).blockTouches(),
    )

    // the cells, under the search field, scrolled
    val barH = if (view.selecting) z.selectBar else 0f
    val areaTop = top + z.listTop
    val grid = gridLayout(w)
    val columns = grid.columns.toInt().coerceAtLeast(1)
    val contentH = when (view.view) {
        ViewMode.GRID -> {
            val rows = (view.items.size + columns - 1) / columns
            z.gridTop - z.listTop + rows * grid.pitch - (grid.pitch - Projects.CELL_HEIGHT) + z.bottomInset
        }
        ViewMode.LIST -> view.items.size * z.listRow
    }
    val density = LocalDensity.current.density
    // the cells whose pictures are asked for: those on the screen, and half a screen round them
    // (read in steps of half a screen, so a scroll doesn't draw every cell again)
    val areaH = (h - areaTop - barH).coerceAtLeast(1f)
    val step by remember(areaH, density) { derivedStateOf { (scroll.value / density / (areaH / 2f)).toInt() } }
    val shownTop = (step - 1) * areaH / 2f
    val shownBottom = shownTop + areaH * 2f
    // what lies under a point on the screen: a cell, the back button, the cells' ground or nothing
    val targetAt = rememberUpdatedState { at: Offset ->
        val areaBottom = h - barH
        val cy = at.y - areaTop + scroll.value / density
        when {
            view.inFolder && at.y >= top && at.y <= top + z.header && at.x <= w / 2f -> LibraryDropTarget.Back
            at.y < areaTop || at.y > areaBottom -> LibraryDropTarget.Outside
            view.view == ViewMode.GRID -> {
                val gy = cy - (z.gridTop - z.listTop)
                val pitchX = grid.cellWidth + grid.gap
                val col = kotlin.math.floor((at.x - z.inset) / pitchX).toInt()
                val row = kotlin.math.floor(gy / grid.pitch).toInt()
                val inside = gy >= 0f && col in 0 until columns && at.x - z.inset - col * pitchX <= grid.cellWidth &&
                    gy - row * grid.pitch <= Projects.CELL_HEIGHT
                val item = view.items.getOrNull(row * columns + col)
                if (inside && item != null) LibraryDropTarget.Item(item.id) else LibraryDropTarget.Grid
            }
            else -> view.items.getOrNull(kotlin.math.floor(cy / z.listRow).toInt())?.let { LibraryDropTarget.Item(it.id) } ?: LibraryDropTarget.Grid
        }
    }
    // while a drag goes on, the core hears what is under it every frame (resting on a folder opens it)
    val dragging = dragAt != null
    LaunchedEffect(dragging) {
        while (dragging) {
            withFrameNanos { t ->
                val before = s.revision()
                s.libraryDragOver(dragTarget, t / 1e9)
                if (s.revision() != before) vm.changed()
            }
        }
    }
    Box(
        Modifier.offset(0.dp, areaTop.dp).size(w.dp, (h - areaTop - barH).coerceAtLeast(0f).dp)
            .pointerInput(blocked) {
                if (blocked) return@pointerInput
                // a cell held lifts it (select mode, it checked), then it follows the pointer
                detectDragGesturesAfterLongPress(
                    onDragStart = { local ->
                        val at = Offset(local.x / density, areaTop + local.y / density)
                        val under = targetAt.value(at)
                        if (under is LibraryDropTarget.Item) {
                            renaming = null
                            s.libraryLongPress(under.id)
                            s.libraryDragStart(under.id)
                            dragAt = at
                            dragTarget = under
                            vm.changed()
                        }
                    },
                    onDrag = { change, delta ->
                        val at = dragAt
                        if (at != null) {
                            change.consume()
                            val next = at + Offset(delta.x / density, delta.y / density)
                            dragAt = next
                            dragTarget = targetAt.value(next)
                        }
                    },
                    onDragEnd = {
                        if (dragAt != null) {
                            s.libraryDrop(dragTarget)?.let { renaming = it to newFolderName() }
                            dragAt = null
                            vm.changed()
                        }
                    },
                    onDragCancel = {
                        if (dragAt != null) {
                            s.libraryDragCancel()
                            dragAt = null
                            vm.changed()
                        }
                    },
                )
            }
            .verticalScroll(scroll),
    ) {
        Box(Modifier.size(w.dp, contentH.coerceAtLeast(0f).dp)) {
            view.items.forEachIndexed { i, item ->
                when (view.view) {
                    ViewMode.GRID -> {
                        val x = z.inset + (i % columns) * (grid.cellWidth + grid.gap)
                        val y = z.gridTop - z.listTop + (i / columns) * grid.pitch
                        val shown = y + grid.pitch >= shownTop && y <= shownBottom
                        ClipCell(s, vm, thumbs, view, item, x, y, grid.cellWidth, grid.thumbHeight, shown, renaming, blocked, onRename = { renaming = it }, onClose = onClose)
                    }
                    ViewMode.LIST -> {
                        val y = i * z.listRow
                        val shown = y + z.listRow >= shownTop && y <= shownBottom
                        ClipRow(s, vm, thumbs, view, item, y, w, shown, renaming, blocked, onRename = { renaming = it }, onClose = onClose)
                    }
                }
            }
        }
    }

    // the title's band: pulled down far enough, the sheet closes
    Box(
        Modifier.offset(0.dp, top.dp).size((w / 2f).dp, z.header.dp).pointerInput(Unit) {
            detectVerticalDragGestures(
                onDragEnd = { if (pull > 80f) onClose() else pull = 0f },
                onDragCancel = { pull = 0f },
            ) { change, dy ->
                change.consume()
                pull += dy / density
            }
        },
    )

    // the header, right-aligned: Select (in Import's place on the projects screen), the view mode,
    // add folder, "+"
    At(w - lz.selectRight - lz.selectWidth, top, lz.selectWidth, z.header) {
        Box(Modifier.fillMaxSize().clickable(enabled = !blocked) {
            s.setLibrarySelecting(!view.selecting)
            renaming = null
            vm.changed()
        }, contentAlignment = Alignment.Center) {
            Text(if (view.selecting) "Done" else "Select", color = rgb(k.headerText), fontSize = units(z.headerTextSize), fontFamily = Look.family, maxLines = 1, softWrap = false)
        }
    }
    val gaps = listOf(145f, 70f, 0f)
    val modeIcon = if (view.view == ViewMode.LIST) Icon.LIST else Icon.GRID
    listOf(modeIcon, Icon.ADD_FOLDER, Icon.ADD).forEachIndexed { i, icon ->
        At(w - gaps[i] - z.header, top, z.header, z.header) {
            Canvas(Modifier.fillMaxSize().clickable(enabled = !blocked) {
                when (i) {
                    0 -> popover = ClipPop.VIEW
                    1 -> {
                        s.addLibraryFolder()?.let { renaming = it to newFolderName() }
                        vm.changed()
                    }
                    else -> popover = ClipPop.ADD
                }
            }) { drawIcon(icon, rgb(k.headerText), rgb(k.background)) }
        }
    }

    // the title (or the open folder's name with its back chevron, which leads out) and the tabs
    val titleMid = top + z.titleMid
    val titleColour = if (view.dropBack) rgb(k.title).copy(alpha = view.dropAlpha) else rgb(k.title)
    if (view.inFolder) {
        At(z.backX + 10f - 25f, titleMid + 2.5f - 25f, 50f, 50f) {
            Canvas(Modifier.fillMaxSize()) { drawIcon(Icon.BACK, titleColour, rgb(k.background)) }
        }
        Box(Modifier.offset(z.titleX.dp, (titleMid - 22f).dp).size((w / 2f - z.titleX).dp, 44.dp).clickable(enabled = !blocked) {
            s.libraryBack()
            renaming = null
            vm.changed()
        })
        TextAt(z.backNameX, titleMid, view.title, z.titleSize, titleColour, FontWeight.Bold, width = 170f)
    } else {
        TextAt(z.titleX, titleMid, view.title, z.titleSize, titleColour, FontWeight.Bold, width = 170f)
    }
    // the tabs centred, or (a narrow screen) kept clear of the title as it reads
    val titleMeasurer = rememberTextMeasurer()
    val titleStyle = TextStyle(fontSize = units(z.titleSize), fontFamily = Look.family, fontWeight = FontWeight.Bold)
    val titleWidth = (titleMeasurer.measure(view.title, titleStyle).size.width / density).coerceAtMost(170f)
    val tabsAt = sheetTabs(w, (if (view.inFolder) z.backNameX else z.titleX) + titleWidth)
    val segLeft = tabsAt.x
    val segTop = top + lz.segmentsTop
    Box(Modifier.offset(segLeft.dp, segTop.dp).size(tabsAt.width.dp, lz.segmentsHeight.dp).background(rgb(k.segments), RoundedCornerShape(z.segmentRadius.dp)))
    val tabs = libraryTabs()
    val partW = tabsAt.width / tabs.size.coerceAtLeast(1)
    val chosen = tabs.indexOf(view.tab).coerceAtLeast(0)
    tabs.forEachIndexed { i, tab ->
        val partX = segLeft + i * partW
        if (i > 0 && i != chosen && i - 1 != chosen) {
            Box(Modifier.offset((partX - 0.75f).dp, (segTop + 8f).dp).size(1.5.dp, (lz.segmentsHeight - 16f).dp).background(rgb(Look.theme.segmentDivider)))
        }
        At(partX, segTop, partW, lz.segmentsHeight) {
            Box(Modifier.fillMaxSize().clickable(enabled = !blocked) {
                s.setLibraryTab(tab)
                vm.changed()
            }, contentAlignment = Alignment.Center) {
                if (i == chosen) {
                    Box(
                        Modifier.size((partW - 2 * z.segmentInset).dp, (lz.segmentsHeight - 2 * z.segmentInset).dp)
                            .background(rgb(k.segmentSelected), RoundedCornerShape((z.segmentRadius - z.segmentInset).dp)),
                    )
                }
                Text(libraryTabLabel(tab), color = rgb(Look.theme.text), fontSize = units(z.segmentTextSize), fontFamily = Look.family, fontWeight = FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }

    // the search field
    ClipSearchField(s, vm, view, z.inset, top + z.searchTop, w - 2 * z.inset)

    if (view.selecting) ClipSelectBar(s, vm, view, w, h, blocked, onRename = { renaming = it }, onClose = onClose)

    when (popover) {
        ClipPop.VIEW -> ClipViewPopover(s, vm, view, w - gaps[0] - z.header / 2f, top + z.header) { popover = null }
        ClipPop.ADD -> ClipAddMenu(w, w - z.header / 2f, top + z.header, onClose = { popover = null }) { item ->
            popover = null
            when (item) {
                ClipAddItem.CREATE_CLIP -> {
                    s.setLibraryTab(LibraryTab.ANIMATION_CLIPS)
                    form = s.animationClipConfig()
                    vm.changed()
                }
                ClipAddItem.IMPORT_PHOTOS -> startImport(true)
                ClipAddItem.IMPORT_FILES -> startImport(false)
            }
        }
        null -> {}
    }
    form?.let { start ->
        ConfigSheet(w, h, "New Animation Clip", start, emptyList(), onClose = { form = null }) { config ->
            form = null
            if (s.createAnimationClip(config)) onClose() else vm.changed()
        }
    }

    // the cells dragged, under the pointer, with their count when there are more than one
    val at = dragAt
    val first = view.dragging.firstOrNull()?.let { id -> view.items.firstOrNull { it.id == id } }
    if (at != null && first != null) {
        val side = z.listThumb * 1.5f
        val (pw, ph) = if (first.kind == LibraryItemKind.FOLDER || first.width == 0u || first.height == 0u) {
            side to side
        } else {
            val f = side / maxOf(first.width, first.height).toFloat()
            first.width.toFloat() * f to first.height.toFloat() * f
        }
        ClipPicture(s, thumbs, first, at.x - pw / 2f, at.y - ph / 2f, pw, ph, true, false)
        if (view.dragging.size > 1) {
            Box(
                Modifier.offset((at.x + pw / 2f - 11f).dp, (at.y - ph / 2f - 11f).dp).size(22.dp)
                    .background(rgb(k.checkFill), RoundedCornerShape(11.dp)),
                contentAlignment = Alignment.Center,
            ) {
                Text(view.dragging.size.toString(), color = Color.White, fontSize = units(13f), fontFamily = Look.family, fontWeight = FontWeight.Medium, maxLines = 1)
            }
        }
    }
    view.notice?.let { notice ->
        Alert(w, h, "Not Everything Was Copied", notice, listOf("OK" to false)) {
            s.dismissLibraryNotice()
            vm.changed()
        }
    }
}

@Composable
private fun ClipSearchField(s: Session, vm: CanvasViewModel, view: ClipLibraryView, x: Float, y: Float, w: Float) {
    val k = Look.projects
    val z = Projects.sizes
    Box(Modifier.offset(x.dp, y.dp).size(w.dp, z.searchHeight.dp).background(rgb(k.searchFill), RoundedCornerShape(z.searchRadius.dp)))
    At(x + z.searchGlyphX + 8.25f - 25f, y + z.searchHeight / 2f - 25f, 50f, 50f) {
        Canvas(Modifier.fillMaxSize()) { drawIcon(Icon.SEARCH, rgb(k.searchGlyph), rgb(k.searchFill)) }
    }
    var text by remember { mutableStateOf(view.search) }
    Box(Modifier.offset((x + 34f).dp, y.dp).size((w - 40f).dp, z.searchHeight.dp), contentAlignment = Alignment.CenterStart) {
        EndCaretField(
            text,
            onValueChange = {
                text = it
                s.setLibrarySearch(it)
                vm.changed()
            },
            singleLine = true,
            textStyle = TextStyle(color = rgb(k.title), fontSize = units(16.5f), fontFamily = Look.family),
            cursorBrush = SolidColor(rgb(Look.theme.accent1)),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        )
    }
}

/**
 * A clip's picture in the box at ([x], [y]), [w] by [h], on white, or a folder's; ringed and shown
 * at the core's opacity when a drop would land on it ([dropAlpha]).
 */
@Composable
private fun ClipPicture(
    s: Session,
    thumbs: ClipThumbs,
    item: ClipLibraryItem,
    x: Float,
    y: Float,
    w: Float,
    h: Float,
    shown: Boolean,
    selected: Boolean,
    dropAlpha: Float? = null,
) {
    val k = Look.projects
    val z = Projects.sizes
    val shape = RoundedCornerShape(z.thumbRadius.dp)
    if (item.kind == LibraryItemKind.FOLDER) {
        // the folder's picture, drawn in a box of 50 units round it as the projects screen's
        val folderBox = minOf(w, z.folderWidth)
        val side = folderBox * 50f / 40f
        val cy = y + h / 2f - folderBox / z.folderWidth * 1.75f
        At(x + w / 2f - side / 2f, cy - side / 2f, side, side) {
            Canvas(Modifier.fillMaxSize()) {
                drawIcon(Icon.FOLDER_BACK, rgb(k.folderBack), rgb(k.background))
                drawIcon(Icon.FOLDER_FRONT, rgb(k.folderFront), rgb(k.background))
            }
        }
        if (dropAlpha != null) DropMark(x, y, w, h, dropAlpha)
        return
    }
    // a video or a sound: its icon on white
    val icon = when (item.kind) {
        LibraryItemKind.VIDEO -> Icon.EXPORT_VIDEO
        LibraryItemKind.SOUND -> Icon.AUDIO
        else -> null
    }
    if (icon != null) {
        Canvas(Modifier.offset(x.dp, y.dp).size(w.dp, h.dp).clip(shape).background(Color.White)) {
            val side = minOf(size.width, size.height) * 0.5f
            inset((size.width - side) / 2f, (size.height - side) / 2f) { drawIcon(icon, Color(0xFF8E8E8E), Color.White) }
        }
        if (selected) Box(Modifier.offset(x.dp, y.dp).size(w.dp, h.dp).border(z.checkBorder.dp, rgb(k.checkFill), shape))
        return
    }
    val density = LocalDensity.current.density
    val (pw, ph) = (w * density).toInt() to (h * density).toInt()
    val image = thumbs.get(s, item, pw, ph, shown)
    Canvas(Modifier.offset(x.dp, y.dp).size(w.dp, h.dp).clip(shape).background(Color.White)) {
        image?.let { drawImage(it, dstOffset = IntOffset.Zero, dstSize = IntSize(size.width.toInt(), size.height.toInt())) }
    }
    if (selected) Box(Modifier.offset(x.dp, y.dp).size(w.dp, h.dp).border(z.checkBorder.dp, rgb(k.checkFill), shape))
    if (dropAlpha != null) DropMark(x, y, w, h, dropAlpha)
}

/** The cell a drop would land on: ringed, faded to [alpha] (it flickers before a folder opens). */
@Composable
private fun DropMark(x: Float, y: Float, w: Float, h: Float, alpha: Float) {
    val k = Look.projects
    val z = Projects.sizes
    val shape = RoundedCornerShape(z.thumbRadius.dp)
    if (alpha < 1f) Box(Modifier.offset(x.dp, y.dp).size(w.dp, h.dp).background(rgb(k.background).copy(alpha = 1f - alpha), shape))
    Box(Modifier.offset(x.dp, y.dp).size(w.dp, h.dp).border(z.checkBorder.dp, rgb(k.checkFill), shape))
}

/** The name under a cell, or its field while it is renamed in place. */
@Composable
private fun ClipName(
    s: Session,
    vm: CanvasViewModel,
    item: ClipLibraryItem,
    x: Float,
    y: Float,
    w: Float,
    renaming: Pair<ULong, String>?,
    tappable: Boolean,
    onRename: (Pair<ULong, String>?) -> Unit,
) {
    val k = Look.projects
    val z = Projects.sizes
    val folder = item.kind == LibraryItemKind.FOLDER
    val size = if (folder) z.folderNameSize else z.nameSize
    val weight = if (folder) FontWeight.Normal else FontWeight.Medium
    if (renaming?.first == item.id) {
        val focus = remember { FocusRequester() }
        var text by remember { mutableStateOf(renaming.second) }
        var focused by remember { mutableStateOf(false) }
        val latestText by rememberUpdatedState(text)
        val commit = remember(item.id) {
            Once {
                onRename(null)
                s.renameClip(item.id, latestText)
                vm.changed()
            }
        }
        Box(Modifier.offset(x.dp, y.dp).size(w.dp, z.nameHeight.dp), contentAlignment = Alignment.CenterStart) {
            EndCaretField(
                text,
                onValueChange = { text = it },
                singleLine = true,
                textStyle = TextStyle(color = rgb(k.name), fontSize = units(size), fontFamily = Look.family, fontWeight = weight),
                cursorBrush = SolidColor(rgb(Look.theme.accent1)),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { commit() }),
                modifier = Modifier.focusRequester(focus).onFocusChanged {
                    if (focused && !it.isFocused) commit()
                    focused = it.isFocused
                },
            )
        }
        LaunchedEffect(Unit) { focus.requestFocus() }
        return
    }
    Box(
        Modifier.offset(x.dp, y.dp).size(w.dp, z.nameHeight.dp).clickable(enabled = tappable, interactionSource = quiet, indication = null) {
            onRename(item.id to item.name)
        },
        contentAlignment = Alignment.CenterStart,
    ) {
        Text(item.name, color = rgb(k.name), fontSize = units(size), fontFamily = Look.family, fontWeight = weight, maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
    }
}

/** A tap on a cell's picture (a hold is the list's: it lifts the cell to drag it). */
@OptIn(ExperimentalFoundationApi::class)
private fun Modifier.clipPress(s: Session, vm: CanvasViewModel, item: ClipLibraryItem, blocked: Boolean, onClose: () -> Unit): Modifier =
    combinedClickable(
        enabled = !blocked,
        interactionSource = null,
        indication = null,
        onClick = { if (s.libraryTap(item.id)) onClose() else vm.changed() },
    )

@Composable
private fun ClipCell(
    s: Session,
    vm: CanvasViewModel,
    thumbs: ClipThumbs,
    view: ClipLibraryView,
    item: ClipLibraryItem,
    x: Float,
    y: Float,
    cellW: Float,
    thumbH: Float,
    shown: Boolean,
    renaming: Pair<ULong, String>?,
    blocked: Boolean,
    onRename: (Pair<ULong, String>?) -> Unit,
    onClose: () -> Unit,
) {
    val k = Look.projects
    val z = Projects.sizes
    val folder = item.kind == LibraryItemKind.FOLDER
    val frame = if (folder) listOf(0f, cellW) else thumbFrame(cellW, item.width, item.height)
    val tx = x + frame.getOrElse(0) { 0f }
    val tw = frame.getOrElse(1) { cellW }
    Box(Modifier.offset(tx.dp, y.dp).size(tw.dp, thumbH.dp).clipPress(s, vm, item, blocked, onClose))
    val dropAlpha = if (view.dropTarget == item.id) view.dropAlpha else null
    ClipPicture(s, thumbs, item, tx, y, tw, thumbH, shown, view.selecting && item.selected && !folder, dropAlpha)
    if (view.selecting) CheckCircle(x + cellW / 2f, y + z.checkY, item.selected)
    val desc = descriptionFrame(cellW, if (folder) z.folderWidth else tw)
    val dx = x + desc.getOrElse(0) { 0f }
    val dw = desc.getOrElse(1) { cellW }
    ClipName(s, vm, item, dx, y + thumbH + z.nameGap, dw, renaming, !blocked && !view.selecting, onRename)
    TextAt(dx, y + thumbH + z.detailMid, item.detail, z.detailSize, rgb(k.detail), width = dw)
}

@Composable
private fun ClipRow(
    s: Session,
    vm: CanvasViewModel,
    thumbs: ClipThumbs,
    view: ClipLibraryView,
    item: ClipLibraryItem,
    y: Float,
    w: Float,
    shown: Boolean,
    renaming: Pair<ULong, String>?,
    blocked: Boolean,
    onRename: (Pair<ULong, String>?) -> Unit,
    onClose: () -> Unit,
) {
    val k = Look.projects
    val z = Projects.sizes
    Box(Modifier.offset(0.dp, y.dp).size((z.listTextX - 4f).dp, z.listRow.dp).clipPress(s, vm, item, blocked, onClose))
    val tx = z.listThumbX
    val ty = y + z.listThumbY
    ClipPicture(s, thumbs, item, tx, ty, z.listThumb, z.listThumb, shown, false, if (view.dropTarget == item.id) view.dropAlpha else null)
    if (view.selecting) CheckCircle(tx + z.listThumb / 2f, ty + z.listThumb / 2f, item.selected)
    ClipName(s, vm, item, z.listTextX, y + z.listNameMid - z.nameHeight / 2f, w - z.listTextX - z.inset, renaming, !blocked && !view.selecting, onRename)
    TextAt(z.listTextX, y + z.listDetailMid, item.detail, z.detailSize, rgb(k.detail), width = w - z.listTextX - z.inset)
    Box(Modifier.offset(z.listTextX.dp, (y + z.listRow - 1f).dp).size((w - z.listTextX - z.inset).dp, 1.dp).background(rgb(k.separator)))
}

/** Select mode's bar at the bottom: Insert, Edit, Rename, Export, Duplicate, Delete. */
@Composable
private fun ClipSelectBar(
    s: Session,
    vm: CanvasViewModel,
    view: ClipLibraryView,
    w: Float,
    h: Float,
    blocked: Boolean,
    onRename: (Pair<ULong, String>?) -> Unit,
    onClose: () -> Unit,
) {
    val k = Look.projects
    val z = Projects.sizes
    val barTop = h - z.selectBar
    Box(Modifier.offset(0.dp, barTop.dp).size(w.dp, z.selectBar.dp).background(rgb(k.bar)).blockTouches())
    val shown = view.actions.filter { it.shown }
    val labels = shown.map { clipActionLabel(it.action) }
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current.density
    val style = TextStyle(fontSize = units(z.selectTextSize), fontFamily = Look.family)
    val widths = labels.map { measurer.measure(it, style).size.width / density }
    val xs = selectBarLayout(w, widths)
    shown.forEachIndexed { i, a ->
        val tw = widths.getOrElse(i) { 40f }
        val pad = 6.5f
        At(xs.getOrElse(i) { 0f } - pad, barTop, tw + 2 * pad, z.selectBar) {
            Box(Modifier.fillMaxSize().clickable(enabled = a.enabled && !blocked) {
                val one = s.libraryCheckedOne()
                val name = view.items.firstOrNull { it.id == one }?.name
                val close = s.libraryAction(a.action)
                if (a.action == ClipAction.RENAME && one != null && name != null) onRename(one to name)
                if (close) onClose() else vm.changed()
            }, contentAlignment = Alignment.Center) {
                Text(labels.getOrElse(i) { "" }, color = rgb(if (a.enabled) k.barText else k.barTextDisabled), fontSize = units(z.selectTextSize), fontFamily = Look.family, maxLines = 1, softWrap = false)
            }
        }
    }
}

/** A popover card at ([left], [top]) with its arrow pointing up at ([tipX], [tipY]). */
@Composable
internal fun CardWithArrow(left: Float, top: Float, width: Float, height: Float, tipX: Float, tipY: Float) {
    val k = Look.projects
    val z = Projects.sizes
    Box(
        Modifier.offset(left.dp, top.dp).size(width.dp, height.dp)
            .background(rgb(k.background), RoundedCornerShape(z.popoverRadius.dp))
            .border(1.dp, rgb(k.popoverBorder), RoundedCornerShape(z.popoverRadius.dp))
            .blockTouches(),
    )
    At(tipX - z.arrowBase / 2f, tipY, z.arrowBase, z.arrow + 1f) {
        Canvas(Modifier.fillMaxSize()) {
            val path = Path().apply {
                moveTo(0f, size.height)
                lineTo(size.width / 2f, 0f)
                lineTo(size.width, size.height)
            }
            drawPath(Path().apply { addPath(path); close() }, rgb(k.background))
            drawPath(path, rgb(k.popoverBorder), style = Stroke(width = density))
        }
    }
}

/** The view popover under the view mode button ([anchorX], [anchorY] its bottom middle). */
@Composable
private fun ClipViewPopover(s: Session, vm: CanvasViewModel, view: ClipLibraryView, anchorX: Float, anchorY: Float, onClose: () -> Unit) {
    val k = Look.projects
    val z = Projects.sizes
    Box(Modifier.fillMaxSize().clickable(interactionSource = quiet, indication = null, onClick = onClose))
    val sorts = librarySorts()
    val tipY = anchorY + 1.5f
    val left = anchorX - z.popoverWidth / 2f
    val top = tipY + z.arrow
    val height = 2 * z.popoverPad + (2 + sorts.size) * z.popoverRow + 2 * z.popoverGap + 1f + z.popoverSection
    CardWithArrow(left, top, z.popoverWidth, height, anchorX, tipY)
    var y = top + z.popoverPad
    @Composable
    fun Row(label: String, icon: Icon?, onTap: () -> Unit) {
        val rowY = y
        At(left, rowY, z.popoverWidth, z.popoverRow) { Box(Modifier.fillMaxSize().clickable(onClick = onTap)) }
        if (icon != null) {
            At(left + z.popoverIconX + 20f - 25f, rowY + z.popoverRow / 2f - 25f, 50f, 50f) {
                Canvas(Modifier.fillMaxSize()) { drawIcon(icon, rgb(k.title), rgb(k.background)) }
            }
        }
        TextAt(left + z.popoverLabelX, rowY + z.popoverRow / 2f, label, z.popoverTextSize, rgb(k.title), width = z.popoverWidth - z.popoverLabelX)
        y += z.popoverRow
    }
    Row("Grid", Icon.GRID) {
        s.setLibraryView(ViewMode.GRID)
        vm.changed()
    }
    Row("List", Icon.LIST) {
        s.setLibraryView(ViewMode.LIST)
        vm.changed()
    }
    y += z.popoverGap
    Box(Modifier.offset(left.dp, y.dp).size(z.popoverWidth.dp, 1.dp).background(rgb(k.popoverSeparator)))
    y += 1f + z.popoverGap
    TextAt(left + 15.5f, y + z.popoverSection / 2f, "Sort by", z.popoverSectionSize, rgb(k.title), width = z.popoverWidth - 20f)
    y += z.popoverSection
    for (order in sorts) {
        val label = when (order) {
            SortOrder.NAME -> "Name"
            SortOrder.LAST_MODIFIED -> "Last Modified"
            SortOrder.LAST_CREATED -> "Last Created"
            SortOrder.KIND -> "Kind"
        }
        Row(label, if (view.sort == order) Icon.TICK else null) {
            s.setLibrarySort(order)
            vm.changed()
        }
    }
}

/** The "+" menu under the "+" button ([anchorX], [anchorY] its bottom middle), its right edge near the screen's. */
@Composable
private fun ClipAddMenu(w: Float, anchorX: Float, anchorY: Float, onClose: () -> Unit, onPick: (ClipAddItem) -> Unit) {
    val k = Look.projects
    val z = Projects.sizes
    val lz = remember { librarySizes() }
    Box(Modifier.fillMaxSize().clickable(interactionSource = quiet, indication = null, onClick = onClose))
    val groups = clipAddMenu()
    val rows = groups.sumOf { it.size }
    val height = 2 * lz.menuPad + rows * lz.menuRow + (groups.size - 1).coerceAtLeast(0) * (2 * lz.menuGap + 1f)
    val tipY = anchorY + 1.5f
    val right = maxOf(w - 9.5f, anchorX + 20f)
    val left = right - lz.menuWidth
    val top = tipY + z.arrow
    CardWithArrow(left, top, lz.menuWidth, height, anchorX, tipY)
    var y = top + lz.menuPad
    groups.forEachIndexed { g, group ->
        if (g > 0) {
            y += lz.menuGap
            Box(Modifier.offset(left.dp, y.dp).size(lz.menuWidth.dp, 1.dp).background(rgb(k.popoverSeparator)))
            y += 1f + lz.menuGap
        }
        for (item in group) {
            val rowY = y
            At(left, rowY, lz.menuWidth, lz.menuRow) { Box(Modifier.fillMaxSize().clickable { onPick(item) }) }
            val icon = when (item) {
                ClipAddItem.CREATE_CLIP -> Icon.ADD
                ClipAddItem.IMPORT_PHOTOS -> Icon.EXPORT_IMAGE
                ClipAddItem.IMPORT_FILES -> Icon.EXPORT_PROJECT
            }
            At(left + lz.menuIconX - 25f, rowY + lz.menuRow / 2f - 25f, 50f, 50f) {
                Canvas(Modifier.fillMaxSize()) { drawIcon(icon, rgb(k.title), rgb(k.background)) }
            }
            TextAt(left + lz.menuLabelX, rowY + lz.menuRow / 2f, clipAddLabel(item), lz.menuTextSize, rgb(k.title), width = lz.menuWidth - lz.menuLabelX)
            y += lz.menuRow
        }
    }
}
