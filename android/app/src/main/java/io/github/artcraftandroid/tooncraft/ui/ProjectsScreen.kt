package io.github.artcraftandroid.tooncraft.ui

import android.app.Activity
import android.graphics.Bitmap
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.pointerInput
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.LogShare
import io.github.artcraftandroid.tooncraft.core.HelpAction
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.helpCardFrame
import io.github.artcraftandroid.tooncraft.core.helpRows
import io.github.artcraftandroid.tooncraft.core.ItemKind
import io.github.artcraftandroid.tooncraft.core.ProjectLibrary
import io.github.artcraftandroid.tooncraft.core.openingTitle
import io.github.artcraftandroid.tooncraft.core.libraryWorkSheetDelay
import io.github.artcraftandroid.tooncraft.core.LibraryItem
import io.github.artcraftandroid.tooncraft.core.LibraryView
import io.github.artcraftandroid.tooncraft.core.ProjectsSizes
import io.github.artcraftandroid.tooncraft.core.SortOrder
import io.github.artcraftandroid.tooncraft.core.DragView
import io.github.artcraftandroid.tooncraft.core.DropOutcome
import io.github.artcraftandroid.tooncraft.core.DropTarget
import io.github.artcraftandroid.tooncraft.core.TapOutcome
import io.github.artcraftandroid.tooncraft.core.RestoreOutcome
import io.github.artcraftandroid.tooncraft.core.damagedNoticeSeconds
import io.github.artcraftandroid.tooncraft.core.damagedPopoverPlace
import io.github.artcraftandroid.tooncraft.core.DeletePrompt
import io.github.artcraftandroid.tooncraft.core.ProgressSheet
import io.github.artcraftandroid.tooncraft.core.ViewMode
import io.github.artcraftandroid.tooncraft.core.alertLayout
import io.github.artcraftandroid.tooncraft.core.alertSizes
import io.github.artcraftandroid.tooncraft.core.contentHeight
import io.github.artcraftandroid.tooncraft.core.coreVersion
import io.github.artcraftandroid.tooncraft.core.descriptionFrame
import io.github.artcraftandroid.tooncraft.core.gridLayout
import io.github.artcraftandroid.tooncraft.core.headerPositions
import io.github.artcraftandroid.tooncraft.core.headerTextWidths
import io.github.artcraftandroid.tooncraft.core.projectsSizes
import io.github.artcraftandroid.tooncraft.core.scrollBetween
import io.github.artcraftandroid.tooncraft.core.selectBarLayout
import io.github.artcraftandroid.tooncraft.core.thumbFrame
import io.github.artcraftandroid.tooncraft.core.viewPopoverHeight
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

/** The projects screen's sizes, from the core, read once (its colours are [Look.projects]). */
object Projects {
    val sizes: ProjectsSizes = projectsSizes()

    /** The width grid cells and their thumbnails' row are measured against. */
    const val CELL_HEIGHT = 253f
}

/** The popovers the projects screen opens. */
enum class ProjectsPopover { VIEW, HELP }

/**
 * The projects' pictures, made once per version and size by [make] (`id`, width, height) on
 * [worker], off the interface's thread (a project without a picture of its own is read and drawn
 * for it): the screen shows what is [kept] at once and the rest as each is made.
 */
internal class ProjectThumbs<T : Any>(private val make: (String, Int, Int) -> T?) {
    private val made = ConcurrentHashMap<String, Triple<ULong, Pair<Int, Int>, T>>()

    /** Item [id]'s picture at [version] and this size if it has been made; never waits. */
    fun kept(id: String, version: ULong, w: Int, h: Int): T? =
        made[id]?.takeIf { (v, size, _) -> v == version && size == (w to h) }?.third

    /** Item [id]'s picture at [version] and this size, made now if it isn't kept (on [worker]). */
    fun get(id: String, version: ULong, w: Int, h: Int): T? =
        kept(id, version, w, h) ?: make(id, w, h)?.also { made[id] = Triple(version, w to h, it) }

    companion object {
        /** The one thread the pictures are made on, one at a time (a phone's memory is small). */
        val worker: CoroutineDispatcher =
            Executors.newSingleThreadExecutor { Thread(it, "tooncraft-thumbs").apply { isDaemon = true } }.asCoroutineDispatcher()

        /** The library's pictures as the screen draws them. */
        fun of(library: ProjectLibrary) = ProjectThumbs { id, w, h ->
            library.thumbnail(id, w.coerceAtLeast(1).toUInt(), h.coerceAtLeast(1).toUInt())?.let { t ->
                val bitmap = Bitmap.createBitmap(t.width.toInt(), t.height.toInt(), Bitmap.Config.ARGB_8888)
                bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(t.pixels))
                bitmap.asImageBitmap()
            }
        }
    }
}

/** Text placed by the middle of its capitals: from [x] (or centred on it, or ending at it). */
@Composable
fun TextAt(
    x: Float,
    mid: Float,
    text: String,
    size: Float,
    colour: Color,
    weight: FontWeight = FontWeight.Normal,
    align: Alignment = Alignment.CenterStart,
    width: Float = 400f,
) {
    val left = when (align) {
        Alignment.Center -> x - width / 2f
        Alignment.CenterEnd -> x - width
        else -> x
    }
    Box(Modifier.offset(left.dp, (mid - 20f).dp).size(width.dp, 40.dp), contentAlignment = align) {
        Text(
            text,
            color = colour,
            fontSize = units(size),
            fontFamily = Look.family,
            fontWeight = weight,
            maxLines = 1,
            softWrap = false,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/**
 * The projects screen: the header (Help, Select, Import, the view mode, add folder, add), the
 * title or the open folder's back button, the search field, the projects and folders as a grid or a
 * list, select mode with its bar, the view popover, the Help card and the New Project sheet. What
 * each does, and every size and colour, is the core's (`library`, `projects`).
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ProjectsScreen(vm: CanvasViewModel) {
    val lib = vm.library
    val version = vm.version
    val view = remember(version) { lib.view() }
    val k = Look.projects
    val z = Projects.sizes
    val thumbs = remember { ProjectThumbs.of(lib) }
    var popover by remember { mutableStateOf<ProjectsPopover?>(null) }
    var sheet by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf<Pair<String, String>?>(null) }
    var confirmDelete by remember { mutableStateOf<DeletePrompt?>(null) }
    var exportDamaged by remember { mutableStateOf<String?>(null) }
    // a cell being dragged: where the finger is (in the cells' content), and the held cell
    var dragAt by remember { mutableStateOf<Offset?>(null) }
    var dragItem by remember { mutableStateOf<LibraryItem?>(null) }
    var dragView by remember { mutableStateOf<DragView?>(null) }
    val scroll = rememberScrollState()
    val context = LocalContext.current
    // plugins listening told the projects screen opened, each time it does
    LaunchedEffect(Unit) { vm.plugins.galleryOpened() }
    // projects the system ended the app in the middle of are made one whole file again, a while after the
    // screen comes on; the core calls it off as one opens (and here it is asked again if that one couldn't be)
    LaunchedEffect(vm.opening) { if (!vm.opening) lib.finishLeftovers() }
    val importer = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        vm.importFiles(context, uris)
    }
    // files dragged in from another app: taken in as Import takes the files picked
    val drops = remember(vm) {
        object : DragAndDropTarget {
            override fun onDrop(event: DragAndDropEvent): Boolean {
                val drag = event.toAndroidDragEvent()
                val clip = drag.clipData ?: return false
                val uris = (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
                if (uris.isEmpty() || lib.importing()) return false
                val permissions = (context as? Activity)?.requestDragAndDropPermissions(drag)
                vm.importFiles(context, uris, dropped = true) { permissions?.release() }
                return true
            }
        }
    }
    BackHandler(enabled = view.inFolder && !sheet) {
        vm.session.noteBack("Back")
        lib.back()
        vm.changed()
    }

    val focusManager = LocalFocusManager.current
    BoxWithConstraints(
        Modifier.fillMaxSize().background(rgb(k.background))
            .dragAndDropTarget(shouldStartDragAndDrop = { true }, target = drops)
    ) {
        // a tap on nothing in particular lets go of the keyboard (and finishes a rename)
        Box(Modifier.fillMaxSize().clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { focusManager.clearFocus() })
        val w = maxWidth.value
        val h = maxHeight.value
        val top = 0f
        val bottomInset = 0f
        val modal = sheet || confirmDelete != null || vm.message != null || exportDamaged != null || lib.importing() ||
            vm.libraryWork != null
        val covered = modal || popover != null || vm.damaged != null
        val xs = headerPositions(w)
        val widths = headerTextWidths()

        // the cells, under the search field, scrolled
        val barH = if (view.selecting) z.selectBar + bottomInset else 0f
        val areaTop = top + z.listTop
        val grid = gridLayout(w)
        val columns = grid.columns.toInt().coerceAtLeast(1)
        val contentH = contentHeight(w, view.view == ViewMode.LIST, view.items.size.toUInt())
        // what a drag is over: the open folder's title, a cell, the ground among them, or nothing
        val density = LocalDensity.current.density
        // a project an Import made scrolls into sight, as the core says
        LaunchedEffect(vm.showItem) {
            val id = vm.showItem ?: return@LaunchedEffect
            vm.showItem = null
            val from = scroll.value / density
            val to = lib.scrollToItem(id, w, h - areaTop - barH, from) ?: return@LaunchedEffect
            val began = withFrameNanos { it }
            while (true) {
                val at = withFrameNanos { now -> scrollBetween(from, to, (now - began) / 1e9f) }
                scroll.scrollTo((at * density).toInt())
                if (at == to) break
            }
        }
        fun dropTarget(at: Offset): DropTarget =
            lib.dropTarget(w, h - areaTop - barH, at.x, at.y - scroll.value / density, scroll.value / density)
        fun now() = android.os.SystemClock.uptimeMillis() / 1000.0
        val cellDrag = CellDrag(
            start = { item, at ->
                if (lib.dragStart(item.id, now())) {
                    dragItem = item
                    dragAt = at
                    dragView = lib.dragOver(dropTarget(at), now())
                    vm.changed()
                }
            },
            move = { at ->
                dragAt = at
                dragView = lib.dragOver(dropTarget(at), now())
            },
            drop = {
                val at = dragAt
                if (at != null) {
                    when (val outcome = runCatching { lib.dragDrop(dropTarget(at)) }.getOrElse { e -> vm.message = "It couldn't be moved: ${e.message}"; null }) {
                        is DropOutcome.NewFolder -> renaming = outcome.id to "Unnamed"
                        else -> {}
                    }
                }
                dragAt = null
                dragItem = null
                dragView = null
                vm.changed()
            },
        )
        // resting on a folder opens it in time (or on the title, leaves the open one): looked at again when due
        LaunchedEffect(dragView?.due, dragAt == null) {
            val due = dragView?.due ?: return@LaunchedEffect
            delay((due * 1000.0).toLong().coerceAtLeast(16L))
            val at = dragAt ?: return@LaunchedEffect
            val before = lib.view().title
            dragView = lib.dragOver(dropTarget(at), now())
            if (lib.view().title != before) vm.changed()
        }
        Box(Modifier.offset(0.dp, areaTop.dp).size(w.dp, (h - areaTop - barH).coerceAtLeast(0f).dp).verticalScroll(scroll, enabled = dragAt == null)) {
            Box(Modifier.size(w.dp, contentH.coerceAtLeast(0f).dp)) {
                view.items.forEachIndexed { i, item ->
                    when (view.view) {
                        ViewMode.GRID -> {
                            val x = z.inset + (i % columns) * (grid.cellWidth + grid.gap)
                            val y = z.gridTop - z.listTop + (i / columns) * grid.pitch
                            GridCell(vm, lib, thumbs, view, item, x, y, grid.cellWidth, grid.thumbHeight, renaming, covered,
                                cellDrag, onRename = { renaming = it })
                            // the folder a drag rests on flickers before it opens
                            val dv = dragView
                            if (dv != null && dv.target == item.id && dv.targetAlpha < 1f) {
                                Box(Modifier.offset(x.dp, y.dp).size(grid.cellWidth.dp, grid.thumbHeight.dp)
                                    .background(rgb(k.background).copy(alpha = 1f - dv.targetAlpha)))
                            }
                        }
                        ViewMode.LIST -> ListRow(vm, lib, thumbs, view, item, i * z.listRow, w, renaming, covered,
                            cellDrag, onRename = { renaming = it })
                    }
                }
            }
        }
        // the held cell's picture follows the finger, with how many go along
        val held = dragItem
        val at = dragAt
        if (held != null && at != null) {
            val (pw, ph) = if (view.view == ViewMode.GRID) {
                val tw = if (held.kind == ItemKind.PROJECT) thumbFrame(grid.cellWidth, held.width, held.height).getOrElse(1) { grid.cellWidth } else grid.cellWidth
                tw to grid.thumbHeight
            } else z.listThumb to z.listThumb
            val cx = at.x
            val cy = areaTop + at.y - scroll.value / density
            Box(Modifier.fillMaxSize()) {
                val lw = pw * z.dragLift
                val lh = ph * z.dragLift
                Picture(thumbs, held, cx - lw / 2f, cy - lh / 2f, lw, lh, minOf(lw, z.folderWidth), false)
                CountBadge(cx + pw * z.dragLift / 2f, cy - ph * z.dragLift / 2f, (dragView?.ids?.size ?: 1).toUInt())
            }
        }

        // the header, right-aligned
        val labels = listOf("Help", if (view.selecting) "Done" else "Select", "Import")
        labels.forEachIndexed { i, label ->
            val x = xs.getOrElse(i) { 0f }
            At(x, top, widths.getOrElse(i) { 50f }, z.header) {
                Box(Modifier.fillMaxSize().clickable(enabled = !modal) {
                    when (i) {
                        0 -> popover = ProjectsPopover.HELP
                        1 -> {
                            lib.setSelecting(!view.selecting)
                            vm.changed()
                        }
                        else -> importer.launch(arrayOf("*/*"))
                        // (the picker can't filter by ending: what isn't taken is told)
                    }
                }, contentAlignment = Alignment.Center) {
                    Text(label, color = rgb(k.headerText), fontSize = units(z.headerTextSize), fontFamily = Look.family, maxLines = 1, softWrap = false)
                }
            }
        }
        val modeIcon = if (view.view == ViewMode.LIST) Icon.LIST else Icon.GRID
        listOf(3 to modeIcon, 4 to Icon.ADD_FOLDER, 5 to Icon.ADD).forEach { (i, icon) ->
            At(xs.getOrElse(i) { 0f }, top, z.header, z.header) {
                Canvas(Modifier.fillMaxSize().clickable(enabled = !modal) {
                    when (i) {
                        3 -> popover = if (popover == ProjectsPopover.VIEW) null else ProjectsPopover.VIEW
                        4 -> vm.addFolder()?.let { renaming = it to "Unnamed" }
                        else -> sheet = true
                    }
                }) { drawIcon(icon, rgb(k.headerText), rgb(k.background)) }
            }
        }

        // the title, or the open folder's name with its back chevron
        val titleMid = top + z.titleMid
        if (view.inFolder) {
            At(z.backX + 10f - 25f, titleMid + 2.5f - 25f, 50f, 50f) {
                Canvas(Modifier.fillMaxSize()) { drawIcon(Icon.BACK, rgb(k.title), rgb(k.background)) }
            }
            Box(Modifier.offset(z.titleX.dp, (titleMid - 22f).dp).size((w - 2 * z.titleX).dp, 44.dp).clickable(enabled = !modal) {
                lib.back()
                vm.changed()
            })
            TextAt(z.backNameX, titleMid, view.title, z.titleSize, rgb(k.title), FontWeight.Bold, width = w - z.backNameX - z.inset)
        } else {
            TextAt(z.titleX, titleMid, view.title, z.titleSize, rgb(k.title), FontWeight.Bold, width = w - 2 * z.titleX)
        }

        // the search field
        SearchField(vm, lib, view, z.inset, top + z.searchTop, w - 2 * z.inset)

        if (view.selecting) SelectBar(vm, lib, view, w, h, bottomInset, modal, onRename = { renaming = it }, onDelete = {
            confirmDelete = lib.deletePrompt()
            vm.changed()
        })

        when (popover) {
            ProjectsPopover.VIEW -> ViewPopover(vm, lib, view, xs.getOrElse(3) { 0f } + 25f, top + z.header) { popover = null }
            ProjectsPopover.HELP -> HelpCard(w, h, onClose = { popover = null }, onShareLog = {
                popover = null
                LogShare.share(context) { vm.message = it }
            }, onPage = { row, ask ->
                popover = null
                vm.openHelp(row, ask)
            })
            null -> {}
        }
        HelpPages(vm, w, h)
        vm.damaged?.let { at ->
            DamagedCard(vm, lib, at, w, h, onExport = { exportDamaged = it }, onDelete = { confirmDelete = it })
        }
        exportDamaged?.let { id ->
            val message = remember(id) { lib.damagedMenu(id)?.exportMessage ?: "" }
            Alert(w, h, "", message, listOf("Cancel" to false, "OK" to false)) { i ->
                exportDamaged = null
                if (i == 1) vm.exportDamaged(context, id)
            }
        }
        vm.notice?.let { title ->
            LaunchedEffect(title) {
                delay((damagedNoticeSeconds() * 1000f).toLong())
                vm.notice = null
            }
            Alert(w, h, title, "", emptyList()) {}
        }
        confirmDelete?.let { ask ->
            Alert(w, h, ask.title, ask.message, listOf("Cancel" to false, "Delete" to true)) { i ->
                confirmDelete = null
                if (i == 1) vm.deleteItems(ask.ids)
            }
        }
        if (sheet) NewProjectSheet(vm, w, h) { sheet = false }
        vm.message?.let { m -> Alert(w, h, "Something went wrong", m, listOf("OK" to false)) { vm.message = null } }
        // safe mode's question after a start that followed a crash with plugins on
        SafeModeAsk(vm, w, h)
        ImportSheet(vm, lib, w, h)
        // a project being read (a large one takes a while): over everything, until the editor comes on
        if (vm.opening) ProgressOverlay(w, h, openingTitle(), null, null)
        // project files being copied or deleted off this thread: its sheet once it takes a moment
        vm.libraryWork?.let { title -> LibraryWorkSheet(title, w, h) }
    }
}

/** The sheet over the projects screen while its file work runs ([title]), once it has run a moment. */
@Composable
private fun LibraryWorkSheet(title: String, w: Float, h: Float) {
    var shown by remember(title) { mutableStateOf(false) }
    LaunchedEffect(title) {
        delay((libraryWorkSheetDelay() * 1000f).toLong())
        shown = true
    }
    if (shown) ProgressOverlay(w, h, title, null, null)
}

/**
 * Import's progress sheet while it runs (over everything, Cancel stopping it), then what it did
 * handed to [vm] (see [CanvasViewModel.imported]).
 */
@Composable
private fun ImportSheet(vm: CanvasViewModel, lib: ProjectLibrary, w: Float, h: Float) {
    var sheet by remember { mutableStateOf<ProgressSheet?>(null) }
    val importing = remember(vm.version) { lib.importing() }
    LaunchedEffect(importing) {
        while (lib.importing()) {
            sheet = lib.progressSheet()
            val report = lib.importDone()
            if (report != null) {
                vm.imported(report)
                break
            }
            delay(16)
        }
        sheet = null
    }
    sheet?.let { p -> ProgressOverlay(w, h, p.title, p.fraction, if (p.cancellable) ({ lib.cancelImport() }) else null) }
}

@Composable
private fun SearchField(vm: CanvasViewModel, lib: ProjectLibrary, view: LibraryView, x: Float, y: Float, w: Float) {
    val k = Look.projects
    val z = Projects.sizes
    Box(Modifier.offset(x.dp, y.dp).size(w.dp, z.searchHeight.dp).background(rgb(k.searchFill), RoundedCornerShape(z.searchRadius.dp)))
    At(x + z.searchGlyphX + 8.25f - 25f, y + z.searchHeight / 2f - 25f, 50f, 50f) {
        Canvas(Modifier.fillMaxSize()) { drawIcon(Icon.SEARCH, rgb(k.searchGlyph), rgb(k.searchFill)) }
    }
    // a folder opened or left starts with the field empty, as the library does
    var text by remember(view.title, view.inFolder) { mutableStateOf(view.search) }
    Box(Modifier.offset((x + 34f).dp, y.dp).size((w - 40f).dp, z.searchHeight.dp), contentAlignment = Alignment.CenterStart) {
        EndCaretField(
            text,
            onValueChange = {
                text = it
                lib.setSearch(it)
                vm.changed()
            },
            singleLine = true,
            textStyle = TextStyle(color = rgb(k.title), fontSize = units(16.5f), fontFamily = Look.family),
            cursorBrush = SolidColor(rgb(Look.theme.accent1)),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        )
    }
}

/** A project's or folder's picture in the box at ([x], [y]), [w] by [h]. */
@Composable
private fun Picture(thumbs: ProjectThumbs<ImageBitmap>, item: LibraryItem, x: Float, y: Float, w: Float, h: Float, folderBox: Float, selected: Boolean) {
    val k = Look.projects
    val z = Projects.sizes
    val shape = RoundedCornerShape(z.thumbRadius.dp)
    when (item.kind) {
        ItemKind.PROJECT -> {
            val density = LocalDensity.current.density
            val (pw, ph) = (w * density).toInt() to (h * density).toInt()
            // (made off the interface's thread: the cell is white until its picture comes)
            val image by produceState(thumbs.kept(item.id, item.version, pw, ph), item.id, item.version, pw, ph) {
                value = thumbs.kept(item.id, item.version, pw, ph)
                    ?: withContext(ProjectThumbs.worker) { thumbs.get(item.id, item.version, pw, ph) }
            }
            Canvas(Modifier.offset(x.dp, y.dp).size(w.dp, h.dp).clip(shape).background(Color.White)) {
                image?.let { drawImage(it, dstOffset = IntOffset.Zero, dstSize = IntSize(size.width.toInt(), size.height.toInt())) }
            }
            if (selected) Box(Modifier.offset(x.dp, y.dp).size(w.dp, h.dp).border(z.checkBorder.dp, rgb(k.checkFill), shape))
        }
        ItemKind.FOLDER -> {
            val side = folderBox * 50f / 40f
            val cx = x + w / 2f
            val cy = y + h / 2f - folderBox / z.folderWidth * 1.75f
            At(cx - side / 2f, cy - side / 2f, side, side) {
                Canvas(Modifier.fillMaxSize()) {
                    drawIcon(Icon.FOLDER_BACK, rgb(k.folderBack), rgb(k.background))
                    drawIcon(Icon.FOLDER_FRONT, rgb(k.folderFront), rgb(k.background))
                }
            }
        }
        ItemKind.DAMAGED -> {
            Box(Modifier.offset(x.dp, y.dp).size(w.dp, h.dp).background(rgb(Look.theme.background0), shape), contentAlignment = Alignment.Center) {
                val side = minOf(w, h) * 0.6f
                Canvas(Modifier.size(side.dp)) { drawIcon(Icon.DAMAGED, rgb(k.detail), rgb(Look.theme.background0)) }
            }
        }
    }
}

/** Select mode's check circle centred at ([cx], [cy]). */
@Composable
internal fun CheckCircle(cx: Float, cy: Float, checked: Boolean) {
    val k = Look.projects
    val z = Projects.sizes
    val r = z.check / 2f
    At(cx - 23f, cy - 23f, 46f, 46f) {
        Canvas(Modifier.fillMaxSize()) {
            val u = density
            if (checked) {
                drawCircle(rgb(k.checkFill), radius = r * u)
                drawCircle(Color.White, radius = (r - 0.75f) * u, style = Stroke(width = 1.5f * u))
                drawIcon(Icon.TICK, Color.White, rgb(k.checkFill))
            } else {
                drawCircle(rgb(k.checkRing), radius = (r - 0.75f) * u, style = Stroke(width = 1.5f * u))
            }
        }
    }
}

/** The name under a cell, or its field while it is renamed in place. */
@Composable
private fun NameLine(
    vm: CanvasViewModel,
    lib: ProjectLibrary,
    item: LibraryItem,
    x: Float,
    y: Float,
    w: Float,
    size: Float,
    weight: FontWeight,
    renaming: Pair<String, String>?,
    tappable: Boolean,
    onRename: (Pair<String, String>?) -> Unit,
) {
    val k = Look.projects
    val z = Projects.sizes
    if (renaming?.first == item.id) {
        val focus = remember { FocusRequester() }
        var text by remember { mutableStateOf(renaming.second) }
        val latestText by rememberUpdatedState(text)
        val commit = remember(item.id) {
            Once {
                onRename(null)
                vm.rename(item.id, latestText)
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
                modifier = Modifier.focusRequester(focus),
                // kept when typing ends: Done, a tap on nothing in particular
                onEnd = { commit() },
            )
        }
        LaunchedEffect(Unit) { focus.requestFocus() }
        return
    }
    Box(
        Modifier.offset(x.dp, y.dp).size(w.dp, z.nameHeight.dp)
            .clickable(enabled = tappable, interactionSource = remember { MutableInteractionSource() }, indication = null) {
                onRename(item.id to item.name)
            },
        contentAlignment = Alignment.CenterStart,
    ) {
        Text(item.name, color = rgb(k.name), fontSize = units(size), fontFamily = Look.family, fontWeight = weight, maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
    }
}

/** What a held cell's drag tells the screen: it started (the cell, where), the finger moved, it was let go. */
class CellDrag(val start: (LibraryItem, Offset) -> Unit, val move: (Offset) -> Unit, val drop: () -> Unit)

/**
 * A cell's presses: a tap (let go before a long press's time) taps it; held that long it starts a
 * drag (select mode with it checked), which follows the finger until it is let go. Positions are
 * in the cells' content: the box's own place ([x], [y]) plus the finger's in it.
 */
private fun Modifier.press(vm: CanvasViewModel, lib: ProjectLibrary, item: LibraryItem, blocked: Boolean, cellDrag: CellDrag, x: Float, y: Float, picture: DamagedAt): Modifier =
    pointerInput(item.id, blocked, x, y, picture) {
        if (blocked) return@pointerInput
        fun content(p: Offset) = Offset(x + p.x / density, y + p.y / density)
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            var released = false
            var lost = false
            withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                if (waitForUpOrCancellation() == null) lost = true else released = true
            }
            if (released) {
                vm.tapped(lib.tap(item.id), picture)
                return@awaitEachGesture
            }
            if (lost) return@awaitEachGesture
            cellDrag.start(item, content(down.position))
            drag(down.id) { change ->
                cellDrag.move(content(change.position))
                change.consume()
            }
            cellDrag.drop()
        }
    }

@Composable
private fun GridCell(
    vm: CanvasViewModel,
    lib: ProjectLibrary,
    thumbs: ProjectThumbs<ImageBitmap>,
    view: LibraryView,
    item: LibraryItem,
    x: Float,
    y: Float,
    cellW: Float,
    thumbH: Float,
    renaming: Pair<String, String>?,
    blocked: Boolean,
    cellDrag: CellDrag,
    onRename: (Pair<String, String>?) -> Unit,
) {
    val k = Look.projects
    val z = Projects.sizes
    val folder = item.kind == ItemKind.FOLDER
    val frame = if (item.kind == ItemKind.PROJECT) thumbFrame(cellW, item.width, item.height) else listOf(0f, cellW)
    val tx = x + frame.getOrElse(0) { 0f }
    val tw = frame.getOrElse(1) { cellW }
    val picture = DamagedAt(item.id, tx, y, tw, thumbH)
    vm.pictures[item.id] = picture
    Box(Modifier.offset(tx.dp, y.dp).size(tw.dp, thumbH.dp).press(vm, lib, item, blocked, cellDrag, tx, y, picture))
    Picture(thumbs, item, tx, y, tw, thumbH, z.folderWidth, view.selecting && item.selected && !folder)
    if (view.selecting) CheckCircle(x + cellW / 2f, y + z.checkY, item.selected)
    val desc = descriptionFrame(cellW, if (folder) z.folderWidth else tw)
    val dx = x + desc.getOrElse(0) { 0f }
    val dw = desc.getOrElse(1) { cellW }
    val nameTop = y + thumbH + z.nameGap
    NameLine(
        vm, lib, item, dx, nameTop, dw,
        if (folder) z.folderNameSize else z.nameSize,
        if (folder) FontWeight.Normal else FontWeight.Medium,
        renaming, !blocked && !view.selecting && item.kind != ItemKind.DAMAGED, onRename,
    )
    TextAt(dx, y + thumbH + z.detailMid, item.detail, z.detailSize, rgb(k.detail), width = dw)
}

@Composable
private fun ListRow(
    vm: CanvasViewModel,
    lib: ProjectLibrary,
    thumbs: ProjectThumbs<ImageBitmap>,
    view: LibraryView,
    item: LibraryItem,
    y: Float,
    w: Float,
    renaming: Pair<String, String>?,
    blocked: Boolean,
    cellDrag: CellDrag,
    onRename: (Pair<String, String>?) -> Unit,
) {
    val k = Look.projects
    val z = Projects.sizes
    val tx = z.listThumbX
    val ty = y + z.listThumbY
    val picture = DamagedAt(item.id, tx, ty, z.listThumb, z.listThumb)
    vm.pictures[item.id] = picture
    Box(Modifier.offset(0.dp, y.dp).size((w - z.inset).dp, z.listRow.dp).press(vm, lib, item, blocked, cellDrag, 0f, y, picture))
    Picture(thumbs, item, tx, ty, z.listThumb, z.listThumb, z.listThumb, false)
    if (view.selecting) CheckCircle(tx + z.listThumb / 2f, ty + z.listThumb / 2f, item.selected)
    NameLine(
        vm, lib, item, z.listTextX, y + z.listNameMid - z.nameHeight / 2f, w - z.listTextX - z.inset,
        z.nameSize, FontWeight.Medium, renaming, !blocked && !view.selecting && item.kind != ItemKind.DAMAGED, onRename,
    )
    TextAt(z.listTextX, y + z.listDetailMid, item.detail, z.detailSize, rgb(k.detail), width = w - z.listTextX - z.inset)
    Box(Modifier.offset(z.listTextX.dp, (y + z.listRow - 1f).dp).size((w - z.listTextX - z.inset).dp, 1.dp).background(rgb(k.separator)))
}

/** Select mode's bar at the bottom. */
@Composable
private fun SelectBar(
    vm: CanvasViewModel,
    lib: ProjectLibrary,
    view: LibraryView,
    w: Float,
    h: Float,
    bottomInset: Float,
    modal: Boolean,
    onRename: (Pair<String, String>?) -> Unit,
    onDelete: () -> Unit,
) {
    val k = Look.projects
    val z = Projects.sizes
    val barTop = h - bottomInset - z.selectBar
    Box(Modifier.offset(0.dp, barTop.dp).size(w.dp, (z.selectBar + bottomInset).dp).background(rgb(k.bar)).blockTouches())
    val a = view.actions
    val buttons = listOf("Edit" to a.edit, "Rename" to a.rename, "Export" to a.export, "Duplicate" to a.duplicate, "Delete" to a.delete)
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current.density
    val style = TextStyle(fontSize = units(z.selectTextSize), fontFamily = Look.family)
    val widths = buttons.map { (label, _) -> measurer.measure(label, style).size.width / density }
    val xs = selectBarLayout(w, widths)
    val context = LocalContext.current
    buttons.forEachIndexed { i, (label, enabled) ->
        val tw = widths.getOrElse(i) { 40f }
        val pad = 6.5f
        At(xs.getOrElse(i) { 0f } - pad, barTop, tw + 2 * pad, z.selectBar) {
            Box(Modifier.fillMaxSize().clickable(enabled = enabled && !modal) {
                when (i) {
                    0 -> {
                        val id = lib.selectedOne()?.id
                        vm.tapped(lib.editSelected(), id?.let { vm.pictures[it] } ?: DamagedAt(id ?: "", w / 2f, h / 2f, 0f, 0f))
                    }
                    1 -> lib.selectedOne()?.let { onRename(it.id to it.name) }
                    2 -> vm.exportSelected(context)
                    3 -> vm.duplicateSelected()
                    else -> onDelete()
                }
            }, contentAlignment = Alignment.Center) {
                Text(label, color = rgb(if (enabled) k.barText else k.barTextDisabled), fontSize = units(z.selectTextSize), fontFamily = Look.family, maxLines = 1, softWrap = false)
            }
        }
    }
}

/** Taps outside a card close it; taps on it stay with it. */
@Composable
private fun Outside(onClose: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Box(Modifier.fillMaxSize().clickable(interactionSource = source, indication = null, onClick = onClose))
}

/** The view popover under the view mode button ([anchorX], [anchorY] its bottom middle). */
@Composable
private fun ViewPopover(vm: CanvasViewModel, lib: ProjectLibrary, view: LibraryView, anchorX: Float, anchorY: Float, onClose: () -> Unit) {
    val k = Look.projects
    val z = Projects.sizes
    Outside(onClose)
    val tipY = anchorY + 1.5f
    val left = anchorX - z.popoverWidth / 2f
    val top = tipY + z.arrow
    val height = viewPopoverHeight()
    Box(
        Modifier.offset(left.dp, top.dp).size(z.popoverWidth.dp, height.dp)
            .background(rgb(k.background), RoundedCornerShape(z.popoverRadius.dp))
            .border(1.dp, rgb(k.popoverBorder), RoundedCornerShape(z.popoverRadius.dp))
            .blockTouches(),
    )
    At(anchorX - z.arrowBase / 2f, tipY, z.arrowBase, z.arrow + 1f) {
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
        lib.setViewMode(ViewMode.GRID)
        vm.changed()
    }
    Row("List", Icon.LIST) {
        lib.setViewMode(ViewMode.LIST)
        vm.changed()
    }
    y += z.popoverGap
    Box(Modifier.offset(left.dp, y.dp).size(z.popoverWidth.dp, 1.dp).background(rgb(k.popoverSeparator)))
    y += 1f + z.popoverGap
    TextAt(left + 15.5f, y + z.popoverSection / 2f, "Sort by", z.popoverSectionSize, rgb(k.title), width = z.popoverWidth - 20f)
    y += z.popoverSection
    for ((label, order) in listOf("Name" to SortOrder.NAME, "Last Modified" to SortOrder.LAST_MODIFIED, "Last Created" to SortOrder.LAST_CREATED, "Kind" to SortOrder.KIND)) {
        Row(label, if (view.sort == order) Icon.TICK else null) {
            lib.setSort(order)
            vm.changed()
        }
    }
}

/**
 * The Help card in the middle of the screen (the projects screen's Help, and the editor menu's): the
 * core's rows, each taking a tap: a page's ([onPage], its place and whether it asks first) or Share
 * Log ([onShareLog]); a tap outside closes it. On a screen too short for it (a phone on its side) it
 * keeps on the screen, its rows scrolling under the header.
 */
@Composable
internal fun HelpCard(w: Float, h: Float, onClose: () -> Unit, onShareLog: () -> Unit, onPage: (Int, Boolean) -> Unit) {
    val k = Look.projects
    val z = Projects.sizes
    Outside(onClose)
    val rows = remember { helpRows() }
    val frame = helpCardFrame(h)
    val height = frame.height
    val left = (w - z.helpWidth) / 2f
    val top = frame.top
    Box(
        Modifier.offset(left.dp, top.dp).size(z.helpWidth.dp, height.dp)
            .background(rgb(k.helpFill), RoundedCornerShape(z.helpRadius.dp))
            .border(1.dp, rgb(k.helpBorder), RoundedCornerShape(z.helpRadius.dp))
            .blockTouches(),
    )
    val cx = left + z.helpWidth / 2f
    TextAt(cx, top + 25.5f, "Help", 14.5f, rgb(k.helpTitle), FontWeight.SemiBold, Alignment.Center, z.helpWidth)
    TextAt(cx, top + 47.5f, "ToonCraft " + coreVersion(), 14.5f, rgb(k.helpVersion), align = Alignment.Center, width = z.helpWidth)
    Box(Modifier.offset(left.dp, (top + z.helpHeader).dp).size(z.helpWidth.dp, 1.dp).background(rgb(k.helpBorder)))
    // the rows under the header, scrolling when the card is shorter than they are
    val listTop = top + z.helpHeader + 1f
    Box(Modifier.offset(left.dp, listTop.dp).size(z.helpWidth.dp, (top + height - listTop).coerceAtLeast(0f).dp).clipToBounds().verticalScroll(rememberScrollState())) {
        Column {
            rows.forEachIndexed { i, row ->
                Box(
                    Modifier.size(z.helpWidth.dp, z.helpRow.dp).clickable {
                        when (row.action) {
                            HelpAction.SHARE_LOG -> onShareLog()
                            HelpAction.ASK_FIRST -> onPage(i, true)
                            HelpAction.PAGE -> onPage(i, false)
                        }
                    },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(row.label, color = rgb(k.helpRow), fontSize = units(18.5f), fontFamily = Look.family, maxLines = 1, softWrap = false)
                }
                if (i + 1 < rows.size) Box(Modifier.size(z.helpWidth.dp, 1.dp).background(rgb(k.helpSeparator)))
            }
            Box(Modifier.size(z.helpWidth.dp, 4.dp))
        }
    }
}

/** Where a cell's picture is, in the cells' content (the damaged project's popover points at it). */
data class DamagedAt(val id: String, val x: Float, val y: Float, val w: Float, val h: Float)

/**
 * The damaged project [at]'s card in the screen's middle (as the Help card): its title and file name, then Restore
 * from Backup, Export and Delete; a tap outside closes it. Export asks first ([onExport]); Delete's alert goes to
 * [onDelete].
 */
@Composable
private fun DamagedCard(vm: CanvasViewModel, lib: ProjectLibrary, at: DamagedAt, w: Float, h: Float, onExport: (String) -> Unit, onDelete: (DeletePrompt?) -> Unit) {
    val k = Look.projects
    val z = Projects.sizes
    val menu = remember(at.id, vm.version) { lib.damagedMenu(at.id) }
    if (menu == null) {
        LaunchedEffect(at) { vm.damaged = null }
        return
    }
    Outside { vm.damaged = null }
    val place = damagedPopoverPlace(w, h)
    val card = place.card
    Box(
        Modifier.offset(card.x.dp, card.y.dp).size(card.width.dp, card.height.dp)
            .background(rgb(k.helpFill), RoundedCornerShape(z.helpRadius.dp))
            .border(1.dp, rgb(k.helpBorder), RoundedCornerShape(z.helpRadius.dp))
            .blockTouches(),
    )
    val cx = card.x + card.width / 2f
    TextAt(cx, card.y + 25.5f, menu.title, 14.5f, rgb(k.helpTitle), FontWeight.SemiBold, Alignment.Center, card.width)
    TextAt(cx, card.y + 47.5f, menu.description, 14.5f, rgb(k.helpVersion), align = Alignment.Center, width = card.width)
    var y = card.y + z.helpHeader
    Box(Modifier.offset(card.x.dp, y.dp).size(card.width.dp, 1.dp).background(rgb(k.helpBorder)))
    y += 1f
    menu.rows.forEachIndexed { i, label ->
        At(card.x, y, card.width, z.helpRow) {
            Box(Modifier.fillMaxSize().clickable {
                vm.damaged = null
                when (i) {
                    0 -> when (val outcome = lib.restoreDamaged(at.id)) {
                        is RestoreOutcome.Opened -> vm.open(outcome.path)
                        is RestoreOutcome.Refused -> vm.notice = outcome.title
                    }
                    1 -> onExport(at.id)
                    else -> onDelete(lib.damagedDeletePrompt(at.id))
                }
                vm.changed()
            })
        }
        TextAt(cx, y + z.helpRow / 2f, label, 18.5f, rgb(k.helpRow), align = Alignment.Center, width = card.width)
        y += z.helpRow
        if (i + 1 < menu.rows.size) {
            Box(Modifier.offset(card.x.dp, y.dp).size(card.width.dp, 1.dp).background(rgb(k.helpSeparator)))
            y += 1f
        }
    }
}

/**
 * A centred alert: a title, a message, and buttons (true for a destructive one). The title and the
 * message are wrapped here at the core's width, line by line, and the core lays the card, the
 * lines and the buttons out from how many lines each took (`alert`).
 */
@Composable
fun Alert(w: Float, h: Float, title: String, message: String, buttons: List<Pair<String, Boolean>>, onPick: (Int) -> Unit) {
    val k = Look.projects
    val a = remember { alertSizes() }
    val density = LocalDensity.current
    val measurer = rememberTextMeasurer()
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = k.dim)).blockTouches())
    fun style(size: Float, weight: FontWeight) = TextStyle(fontSize = with(density) { size.dp.toSp() }, fontFamily = Look.family, fontWeight = weight)
    val wrap = Constraints(maxWidth = with(density) { a.textWidth.dp.roundToPx() })
    fun lines(text: String, size: Float, weight: FontWeight): List<String> {
        if (text.isEmpty()) return emptyList()
        val r = measurer.measure(text, style(size, weight), constraints = wrap)
        return (0 until r.lineCount).map { text.substring(r.getLineStart(it), r.getLineEnd(it, visibleEnd = true)) }
    }
    val titleLines = lines(title, a.titleSize, FontWeight.SemiBold)
    val messageLines = lines(message, a.messageSize, FontWeight.Normal)
    val labels = buttons.map { (label, _) -> measurer.measure(label, style(a.buttonTextSize, FontWeight.Normal)).size.width / density.density }
    val l = alertLayout(w, h, titleLines.size.toUInt(), messageLines.size.toUInt(), labels)
    val card = l.card
    val shape = RoundedCornerShape(a.radius.dp)
    Box(Modifier.offset(card.x.dp, card.y.dp).size(card.width.dp, card.height.dp).background(rgb(k.alertFill), shape).border(a.edge.dp, rgb(k.alertEdge), shape))
    // each line as wrapped, by the middle of its capitals (the box a little wider so none is cut)
    titleLines.zip(l.titleMids).forEach { (line, mid) -> TextAt(l.textX, mid, line, a.titleSize, rgb(k.alertTitle), FontWeight.SemiBold, width = a.textWidth + 20f) }
    messageLines.zip(l.messageMids).forEach { (line, mid) -> TextAt(l.textX, mid, line, a.messageSize, rgb(k.alertMessage), width = a.textWidth + 20f) }
    buttons.zip(l.buttons).forEachIndexed { i, (button, b) ->
        val (label, destructive) = button
        At(b.x, b.y, b.width, b.height) {
            Box(
                Modifier.fillMaxSize().background(rgb(k.alertButton), RoundedCornerShape(50)).clickable { onPick(i) },
                contentAlignment = Alignment.Center,
            ) { Text(label, color = rgb(if (destructive) k.alertDestructive else k.alertLabel), fontSize = units(a.buttonTextSize), fontFamily = Look.family, maxLines = 1) }
        }
    }
}
