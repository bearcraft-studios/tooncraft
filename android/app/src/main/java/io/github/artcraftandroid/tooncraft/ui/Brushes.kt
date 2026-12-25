package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.input.pointer.PointerType
import io.github.artcraftandroid.tooncraft.core.cardSizes
import io.github.artcraftandroid.tooncraft.core.sliderFollowAlong
import io.github.artcraftandroid.tooncraft.core.sliderGrip
import io.github.artcraftandroid.tooncraft.core.sliderKnobSize
import io.github.artcraftandroid.tooncraft.core.sliderLift
import android.graphics.Bitmap
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import io.github.artcraftandroid.tooncraft.core.BrushAction
import io.github.artcraftandroid.tooncraft.core.ClipAddItem
import io.github.artcraftandroid.tooncraft.core.clipAddLabel
import io.github.artcraftandroid.tooncraft.core.librarySizes
import io.github.artcraftandroid.tooncraft.core.sheetTabs
import io.github.artcraftandroid.tooncraft.core.ToolPopover
import io.github.artcraftandroid.tooncraft.core.besideSource
import io.github.artcraftandroid.tooncraft.core.toolPopoverPlace
import io.github.artcraftandroid.tooncraft.core.textureAddMenu
import io.github.artcraftandroid.tooncraft.core.CollectionAction
import io.github.artcraftandroid.tooncraft.core.LibraryAdd
import io.github.artcraftandroid.tooncraft.core.SharedFile
import io.github.artcraftandroid.tooncraft.core.brushActionIcon
import io.github.artcraftandroid.tooncraft.core.brushListReveal
import io.github.artcraftandroid.tooncraft.core.brushActionLabel
import io.github.artcraftandroid.tooncraft.core.collectionActionIcon
import io.github.artcraftandroid.tooncraft.core.collectionActionLabel
import io.github.artcraftandroid.tooncraft.core.collectionListReveal
import io.github.artcraftandroid.tooncraft.core.libraryAddActions
import io.github.artcraftandroid.tooncraft.core.libraryAddIcon
import io.github.artcraftandroid.tooncraft.core.libraryAddLabel
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.BrushEditorView
import io.github.artcraftandroid.tooncraft.core.Control
import io.github.artcraftandroid.tooncraft.core.EditorCard
import io.github.artcraftandroid.tooncraft.core.EditorRow
import io.github.artcraftandroid.tooncraft.core.EditorTab
import io.github.artcraftandroid.tooncraft.core.BrushEditorLayout
import io.github.artcraftandroid.tooncraft.core.brushEditorLayout
import io.github.artcraftandroid.tooncraft.core.brushEditorRailHeight
import io.github.artcraftandroid.tooncraft.core.brushEditorRailReveal
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.PanelPictures
import io.github.artcraftandroid.tooncraft.core.Phase
import io.github.artcraftandroid.tooncraft.core.PictureKey
import io.github.artcraftandroid.tooncraft.core.RowKind
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.TextureKind
import io.github.artcraftandroid.tooncraft.core.Thumbnail
import io.github.artcraftandroid.tooncraft.core.brushSizes
import io.github.artcraftandroid.tooncraft.core.editorTabIcon
import io.github.artcraftandroid.tooncraft.core.editorTabLabel
import io.github.artcraftandroid.tooncraft.core.textureGrid
import java.io.File
import java.nio.ByteBuffer
import kotlin.math.roundToInt

/** The brush library's and the brush editor's colours, the theme's. */
private object BrushColours {
    private val t get() = Look.theme
    val label get() = rgb(t.editorLabel)
    val track get() = rgb(t.editorTrack)
    val toggleOff get() = rgb(t.toggleOff)
    val tabLabel get() = rgb(t.railLabel)
    val title get() = rgb(t.panelTitle)
    val libraryText get() = rgb(t.secondaryLabel)
    val collectionText get() = rgb(t.quietLabel)
    val selectedCell get() = rgb(t.chosen)
    val selectedName get() = rgb(t.chosenName)
    val editButton get() = rgb(t.rowSelected)
    val editText get() = rgb(t.chosenText)
    val pad get() = rgb(t.pad)
    val actionButton get() = rgb(t.editorButton)
    val actionText get() = rgb(t.buttonText)
    val heading get() = rgb(t.sheetLabel)
    val pickerSelected get() = rgb(t.accent3)
    val search get() = rgb(t.search)
    val segments get() = rgb(t.segmentTrack)
    val segment get() = rgb(t.segmentSelected)
}

private val Z = brushSizes()

/** A picture from the core as a bitmap. */
private fun Thumbnail.image(): ImageBitmap {
    val bitmap = Bitmap.createBitmap(width.toInt(), height.toInt(), Bitmap.Config.ARGB_8888)
    bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(pixels))
    return bitmap.asImageBitmap()
}

/** Pictures made from the core's, kept until what they show changes. */
private object BrushPictures {
    /** The library's previews (some half a megabyte each on a sharp screen), kept while the app runs. */
    val previews = PanelThumbs(PanelPictures.BRUSHES, most = 96)
    val textures = HashMap<Pair<String, Int>, ImageBitmap>()

    fun texture(s: Session, id: String, px: Int): ImageBitmap? =
        textures[id to px] ?: s.texturePicture(id, px.toUInt())?.image()?.also { textures[id to px] = it }
}

/** Text in the interface font, sized in interface units, placed in its box by [align]. */
@Composable
private fun T(text: String, size: Float, colour: Color, weight: FontWeight = FontWeight.Normal, align: TextAlign = TextAlign.Start, modifier: Modifier = Modifier) {
    Text(text, modifier, color = colour, fontSize = units(size), fontFamily = Look.family, fontWeight = weight, textAlign = align, maxLines = 1)
}

/** A box at ([x], [y]) of [w] by [h] whose content sits at its left middle. */
@Composable
private fun LeftAt(x: Float, y: Float, w: Float, h: Float, content: @Composable () -> Unit) {
    Box(Modifier.offset(x.dp, y.dp).size(w.dp, h.dp), contentAlignment = Alignment.CenterStart) { content() }
}

private fun Modifier.tap(onTap: () -> Unit): Modifier = this.then(
    Modifier.clickable(interactionSource = MutableInteractionSource(), indication = null, onClick = onTap),
)

// ---- the library popover ----

/** A step the library's alert asks about first. */
private sealed class LibraryPending {
    data class DeleteBrush(val collection: UInt, val index: UInt) : LibraryPending()
    data class ResetBrush(val collection: UInt, val index: UInt) : LibraryPending()
    data class DeleteCollection(val collection: UInt) : LibraryPending()
}

/**
 * The brush library popover beside the tool bar, its arrow toward the tool at [anchorY]; [w] and
 * [h] the screen's size. Edit Brush opens the brush editor; "+" opens New Brush, New Collection
 * and Import; a long press on a brush or a collection opens its menu.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun BrushLibraryPopover(s: Session, vm: CanvasViewModel, w: Float, h: Float, anchorY: Float, onClose: () -> Unit) {
    val t = Look.theme
    val view = remember(vm.version) { s.brushLibrary() }
    // beside the tool bar, on its left when it is at the screen's right (left-handed)
    val side = remember(vm.version, w) { toolPopoverPlace(ToolPopover.BRUSH_LIBRARY, w, s.appearance().leftHanded) }
    val tipX = side.tipX
    val left = side.left
    val top = Look.sizes.topBar + Z.libraryTopGap
    val bottom = maxOf(h - Z.libraryBottomGap, top + 200f)
    val pw = Z.libraryWidth
    var addMenu by remember { mutableStateOf(false) }
    var brushMenu by remember { mutableStateOf<Triple<UInt, UInt, LibraryMenuAt.Beside>?>(null) }
    var collectionMenu by remember { mutableStateOf<Pair<UInt, LibraryMenuAt.Beside>?>(null) }
    var renamingBrush by remember { mutableStateOf<Triple<UInt, UInt, String>?>(null) }
    var renamingCollection by remember { mutableStateOf<Pair<UInt, String>?>(null) }
    var pending by remember { mutableStateOf<LibraryPending?>(null) }
    var message by remember { mutableStateOf<String?>(null) }
    val context = LocalContext.current
    val importer = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        // what there is to tell of it (a picture a brush names that the file doesn't hold), or what went wrong
        var said: String? = null
        val trouble = brushImportTrouble {
            val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: error("no data")
            said = s.importBrushes(bytes, displayName(context, uri))
        }
        message = trouble ?: said
        vm.changed()
    }
    val source = remember { MutableInteractionSource() }
    Box(Modifier.fillMaxSize().clickable(interactionSource = source, indication = null, onClick = onClose))
    Box(Modifier.offset(left.dp, top.dp).size(pw.dp, (bottom - top).dp).popoverCard().blockTouches())
    // the arrow toward the tool
    val ay = anchorY.coerceIn(top + 26f, bottom - 26f)
    SideArrow(tipX, ay, Z.libraryArrowDepth, Z.libraryArrowHalf, side.arrowRight)
    LeftAt(left + Z.libraryTitleX, top, 200f, Z.libraryHeader) { T("Brushes", Z.libraryTitleSize, BrushColours.libraryText, FontWeight.SemiBold) }
    At(left + Z.libraryAddX, top, 50f, 50f) {
        Canvas(Modifier.fillMaxSize().tap {
            addMenu = !addMenu
            brushMenu = null
            collectionMenu = null
        }) { drawIcon(Icon.ADD, rgb(t.menuLabel), rgb(t.background3)) }
    }
    val listTop = top + Z.libraryHeader + 1f
    val editTop = bottom - Z.editButtonInset - Z.editButtonHeight
    val density = LocalDensity.current.density
    // both columns end above Edit Brush
    val columnHeight = maxOf(editTop - 7f - listTop, 0f)
    // the collections column scrolls when they are more than fit in it; it opens with the one shown
    // in sight, and brings it there when another is or their number changes
    val collections = view.collections.size.toUInt()
    val collectionScroll = rememberScrollState((collectionListReveal(collections, columnHeight, 0f, view.shown) * density).toInt())
    LaunchedEffect(view.shown, collections, columnHeight) {
        // (a collection just added is laid out first: the column scrolls no further than what is)
        withFrameNanos { }
        collectionScroll.scrollTo((collectionListReveal(collections, columnHeight, collectionScroll.value / density, view.shown) * density).toInt())
    }
    Box(
        Modifier.offset((left + 1f).dp, listTop.dp).size(Z.collectionWidth.dp, columnHeight.dp).clipToBounds()
            .verticalScroll(collectionScroll),
    ) {
        Box(Modifier.size(Z.collectionWidth.dp, (view.collections.size * Z.collectionRow).dp)) {
            view.collections.forEachIndexed { i, col ->
                // the row's place in the column (the column 1 in from the card's left)
                val y = i * Z.collectionRow
                val on = i.toUInt() == view.shown
                val colour = if (on) BrushColours.libraryText else BrushColours.collectionText
                Box(
                    Modifier.offset(0.dp, y.dp).size(Z.collectionWidth.dp, Z.collectionRow.dp).combinedClickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                    ) {
                        // a second tap on the collection shown opens its menu
                        if (s.showBrushCollection(i.toUInt())) {
                            // its arrow at the row's place on the screen
                            val screenY = listTop + y - collectionScroll.value / density
                            collectionMenu = i.toUInt() to LibraryMenuAt.Beside(left + 1f, left + 1f + Z.collectionWidth, screenY + Z.collectionRow / 2f)
                        }
                        vm.changed()
                    },
                )
                At(Z.collectionIconX - 1f, y, 40f, 40f) { Canvas(Modifier.fillMaxSize()) { drawIcon(col.icon, colour, rgb(t.background3)) } }
                val renaming = renamingCollection?.takeIf { it.first == i.toUInt() }
                LeftAt(Z.collectionNameX - 1f, y, Z.collectionWidth - Z.collectionNameX, Z.collectionRow) {
                    if (renaming != null) {
                        InPlaceName(renaming.second, Z.collectionNameSize, colour, onChange = { renamingCollection = i.toUInt() to it }) {
                            s.renameCollection(i.toUInt(), renaming.second)
                            renamingCollection = null
                            vm.changed()
                        }
                    } else {
                        T(col.name, Z.collectionNameSize, colour, if (on) FontWeight.SemiBold else FontWeight.Normal)
                    }
                }
            }
        }
    }
    // the previews the core makes away from this thread, as the cells ask for them
    LaunchedEffect(s) { BrushPictures.previews.run(s) }
    // the brush column scrolls when the collection is longer than it; a collection shown anew opens
    // on the brush the tool holds
    val listScroll = rememberScrollState()
    var listFor by remember { mutableStateOf<UInt?>(null) }
    LaunchedEffect(view.shown, view.selected, columnHeight) {
        val from = if (listFor == view.shown) listScroll.value / density else 0f
        val to = view.selected?.let { brushListReveal(view.brushes.size.toUInt(), columnHeight, from, it) } ?: from
        listFor = view.shown
        listScroll.scrollTo((to * density).toInt())
    }
    Box(
        Modifier.offset((left + Z.brushCellX).dp, listTop.dp).size(Z.brushCellWidth.dp, columnHeight.dp).clipToBounds()
            .verticalScroll(listScroll),
    ) {
        Box(Modifier.size(Z.brushCellWidth.dp, (view.brushes.size * Z.brushCellHeight).dp)) {
            view.brushes.forEachIndexed { i, b ->
                // the cell's place in the column
                val y = i * Z.brushCellHeight
                val x = 0f
                val on = view.selected == i.toUInt()
                // whether any of it is in sight: only those cells' previews are asked for
                val inSight by remember(i, columnHeight, density) {
                    derivedStateOf {
                        val from = y * density - listScroll.value
                        from < columnHeight * density && from + Z.brushCellHeight * density > 0f
                    }
                }
                Box(
                    Modifier.offset(x.dp, y.dp).size(Z.brushCellWidth.dp, Z.brushCellHeight.dp)
                        .background(if (on) BrushColours.selectedCell else Color.Transparent, RoundedCornerShape(8.dp))
                        .combinedClickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                        ) {
                            // a second tap on the chosen brush opens its menu
                            if (s.pickBrush(i.toUInt())) {
                                // its menu's arrow at the cell's place on the screen
                                val screenY = listTop + y - listScroll.value / density
                                brushMenu = Triple(view.shown, i.toUInt(), LibraryMenuAt.Beside(left + Z.brushCellX, left + Z.brushCellX + Z.brushCellWidth, screenY + Z.brushCellHeight / 2f))
                            }
                            vm.changed()
                        },
                ) {
                    // drawn in white; in the theme's ink
                    Canvas(Modifier.fillMaxSize()) {
                        if (!inSight) return@Canvas
                        val (pw, ph) = (Z.brushCellWidth * density).toInt().toUInt() to (Z.brushCellHeight * density).toInt().toUInt()
                        val key = PictureKey.Brush(view.shown, i.toUInt(), pw, ph)
                        BrushPictures.previews.picture(b.version, key, b.version, pw)?.let {
                            drawImage(
                                it,
                                dstSize = IntSize(size.width.roundToInt(), size.height.roundToInt()),
                                colorFilter = ColorFilter.tint(rgb(t.ink), androidx.compose.ui.graphics.BlendMode.Modulate),
                            )
                        }
                    }
                }
                val renaming = renamingBrush?.takeIf { it.first == view.shown && it.second == i.toUInt() }
                LeftAt(x + Z.brushNameX, y + Z.brushNameY - 10f, Z.brushCellWidth - 2 * Z.brushNameX, 20f) {
                    val colour = if (on) BrushColours.selectedName else BrushColours.libraryText
                    if (renaming != null) {
                        InPlaceName(renaming.third, Z.brushNameSize, colour, onChange = { renamingBrush = Triple(view.shown, i.toUInt(), it) }) {
                            s.renameBrush(view.shown, i.toUInt(), renaming.third)
                            renamingBrush = null
                            vm.changed()
                        }
                    } else {
                        T(b.name, Z.brushNameSize, colour, FontWeight.Medium)
                    }
                }
            }
        }
    }
    Box(
        Modifier.offset((left + Z.editButtonInset).dp, editTop.dp).size((pw - 2 * Z.editButtonInset).dp, Z.editButtonHeight.dp)
            .background(BrushColours.editButton, RoundedCornerShape(8.dp))
            .tap {
                if (s.openBrushEditor()) onClose()
                vm.changed()
            },
        contentAlignment = Alignment.Center,
    ) { T("Edit Brush", Z.editButtonSize, BrushColours.editText) }

    if (addMenu) {
        val items = libraryAddActions().map { Triple(it, libraryAddLabel(it), libraryAddIcon(it)) }
        LibraryMenu(w, h, LibraryMenuAt.Below(Offset(left + Z.libraryAddX + 25f, top + 44f)), items, onClose = { addMenu = false }) { action ->
            addMenu = false
            when (action) {
                LibraryAdd.NEW_BRUSH -> s.newBrush()
                LibraryAdd.NEW_COLLECTION -> renamingCollection = s.newCollection() to "Unnamed"
                LibraryAdd.IMPORT -> importer.launch(arrayOf("*/*"))
            }
            vm.changed()
        }
    }
    brushMenu?.let { (col, i, at) ->
        val items = remember(vm.version, col, i) { s.brushActions(col, i) }.map { Triple(it, brushActionLabel(it), brushActionIcon(it)) }
        LibraryMenu(w, h, at, items, onClose = { brushMenu = null }) { action ->
            brushMenu = null
            when (action) {
                BrushAction.RENAME -> renamingBrush = Triple(col, i, view.brushes.getOrNull(i.toInt())?.name ?: "")
                BrushAction.SHARE -> shareFile(s.brushFile(col, i), context)
                BrushAction.RESET -> pending = LibraryPending.ResetBrush(col, i)
                BrushAction.DELETE -> pending = LibraryPending.DeleteBrush(col, i)
                BrushAction.EDIT -> if (s.brushAction(col, i, action)) onClose()
                BrushAction.DUPLICATE -> s.brushAction(col, i, action)
            }
            vm.changed()
        }
    }
    collectionMenu?.let { (col, at) ->
        val items = remember(vm.version, col) { s.collectionActions(col) }.map { Triple(it, collectionActionLabel(it), collectionActionIcon(it)) }
        LibraryMenu(w, h, at, items, onClose = { collectionMenu = null }) { action ->
            collectionMenu = null
            when (action) {
                CollectionAction.RENAME -> renamingCollection = col to (view.collections.getOrNull(col.toInt())?.name ?: "")
                CollectionAction.SHARE -> shareFile(s.collectionFile(col), context)
                CollectionAction.DELETE -> pending = LibraryPending.DeleteCollection(col)
                CollectionAction.DUPLICATE -> s.collectionAction(col, action)
            }
            vm.changed()
        }
    }
    pending?.let { p ->
        val ask = when (p) {
            is LibraryPending.DeleteBrush -> s.libraryConfirm(p.collection, p.index, false)
            is LibraryPending.ResetBrush -> s.libraryConfirm(p.collection, p.index, true)
            is LibraryPending.DeleteCollection -> s.libraryConfirm(p.collection, null, false)
        }
        if (ask == null) {
            pending = null
        } else {
            Alert(w, h, ask.title, ask.message, listOf("Cancel" to false, ask.confirm to true)) { choice ->
                pending = null
                if (choice == 1) {
                    when (p) {
                        is LibraryPending.DeleteBrush -> s.brushAction(p.collection, p.index, BrushAction.DELETE)
                        is LibraryPending.ResetBrush -> s.brushAction(p.collection, p.index, BrushAction.RESET)
                        is LibraryPending.DeleteCollection -> s.collectionAction(p.collection, CollectionAction.DELETE)
                    }
                }
                vm.changed()
            }
        }
    }
    message?.let { m -> Alert(w, h, "Brushes", m, listOf("OK" to false)) { message = null } }
}

/** A name typed in place (a rename): Done, a press outside it or leaving it keeps it ([onEnd]). */
@Composable
private fun InPlaceName(value: String, size: Float, colour: Color, onChange: (String) -> Unit, onEnd: () -> Unit) {
    val focus = remember { FocusRequester() }
    EndCaretField(
        value,
        onChange,
        Modifier.fillMaxWidth().focusRequester(focus),
        singleLine = true,
        textStyle = TextStyle(color = colour, fontSize = units(size), fontFamily = Look.family),
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
        cursorBrush = androidx.compose.ui.graphics.SolidColor(colour),
        onEnd = onEnd,
    )
    LaunchedEffect(Unit) { focus.requestFocus() }
}

/**
 * Where a library menu sits: under a point (its arrow up at it) or beside a row or cell from [x0] to [x1] at [y], its
 * arrow's tip 4 in from the end on the side it shows on (right of it, else left of it: the core's besideSource).
 */
private sealed class LibraryMenuAt {
    data class Below(val tip: Offset) : LibraryMenuAt()
    data class Beside(val x0: Float, val x1: Float, val y: Float) : LibraryMenuAt()
}

/** A library menu of [items] (each with its label and icon); a tap outside closes it. */
@Composable
private fun <T> LibraryMenu(w: Float, h: Float, at: LibraryMenuAt, items: List<Triple<T, String, Icon>>, onClose: () -> Unit, onPick: (T) -> Unit) {
    val t = Look.theme
    val height = 2 * Z.menuPad + items.size * Z.menuRow
    val (left, top, arrow) = when (at) {
        is LibraryMenuAt.Below -> {
            val l = (at.tip.x - Z.menuWidth / 2f).coerceIn(10f, (w - Z.menuWidth - 10f).coerceAtLeast(10f))
            val tp = at.tip.y + Z.menuArrow
            Triple(l, tp, listOf(Offset(at.tip.x - 13f, tp + 0.5f), at.tip, Offset(at.tip.x + 13f, tp + 0.5f)))
        }
        is LibraryMenuAt.Beside -> {
            val tp = (at.y - height / 2f).coerceIn(10f, (h - height - 10f).coerceAtLeast(10f))
            val side = besideSource(at.x0 + 4f, at.x1 - 4f, 0f, Z.menuArrow, Z.menuWidth, w, 10f)
            val base = if (side.arrowRight) side.left + Z.menuWidth - 0.5f else side.left + 0.5f
            Triple(side.left, tp, listOf(Offset(base, at.y - 13f), Offset(side.tipX, at.y), Offset(base, at.y + 13f)))
        }
    }
    val source = remember { MutableInteractionSource() }
    Box(Modifier.fillMaxSize().clickable(interactionSource = source, indication = null, onClick = onClose))
    Box(Modifier.offset(left.dp, top.dp).size(Z.menuWidth.dp, height.dp).popoverCard().blockTouches())
    val minX = arrow.minOf { it.x }
    val minY = arrow.minOf { it.y }
    At(minX, minY, arrow.maxOf { it.x } - minX, arrow.maxOf { it.y } - minY) {
        Canvas(Modifier.fillMaxSize()) {
            fun p(o: Offset) = Offset((o.x - minX) * density, (o.y - minY) * density)
            val path = Path().apply {
                moveTo(p(arrow[0]).x, p(arrow[0]).y)
                lineTo(p(arrow[1]).x, p(arrow[1]).y)
                lineTo(p(arrow[2]).x, p(arrow[2]).y)
                close()
            }
            drawPath(path, rgb(t.background3))
            drawLine(rgb(t.popoverBorder), p(arrow[0]), p(arrow[1]), density)
            drawLine(rgb(t.popoverBorder), p(arrow[1]), p(arrow[2]), density)
        }
    }
    items.forEachIndexed { n, (item, label, icon) ->
        val y = top + Z.menuPad + n * Z.menuRow
        Box(Modifier.offset(left.dp, y.dp).size(Z.menuWidth.dp, Z.menuRow.dp).clickable { onPick(item) })
        At(left + Z.menuIconX - Z.menuIcon / 2f, y + Z.menuRow / 2f - Z.menuIcon / 2f, Z.menuIcon, Z.menuIcon) {
            Canvas(Modifier.fillMaxSize()) { drawIcon(icon, rgb(t.menuLabel), rgb(t.background3)) }
        }
        LeftAt(left + Z.menuLabelX, y, Z.menuWidth - Z.menuLabelX, Z.menuRow) { T(label, Z.menuLabelSize, rgb(t.menuLabel)) }
    }
}

/** A file's name as the system's picker gives it. */
internal fun displayName(context: android.content.Context, uri: android.net.Uri): String =
    context.contentResolver.query(uri, arrayOf(android.provider.OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
        if (c.moveToFirst()) c.getString(0) else null
    } ?: (uri.lastPathSegment ?: "Brushes")

/** Share: a brush's or collection's file handed to the system's share sheet. */
private fun shareFile(file: SharedFile?, context: android.content.Context) {
    if (file == null) return
    val dir = File(context.cacheDir, "export").apply { mkdirs() }
    val out = File(dir, file.name)
    try {
        out.writeBytes(file.bytes)
        val uri = FileProvider.getUriForFile(context, context.packageName + ".files", out)
        val send = android.content.Intent(android.content.Intent.ACTION_SEND).putExtra(android.content.Intent.EXTRA_STREAM, uri)
        send.type = "application/octet-stream"
        send.addFlags(android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
        context.startActivity(io.github.artcraftandroid.tooncraft.canvas.ShareSheet.of(context, send))
    } catch (e: Exception) {
        io.github.artcraftandroid.tooncraft.RunLog.failed("sharing brushes", e)
    }
}

// ---- the brush editor ----

/** The brush editor over the whole screen ([w] by [h]). */
@Composable
fun BrushEditorScreen(s: Session, vm: CanvasViewModel, view: BrushEditorView, w: Float, h: Float) {
    val t = Look.theme
    Box(Modifier.fillMaxSize().background(rgb(t.background2)).blockTouches())
    // a rail of icons, or on a wide screen a sidebar of icons and labels with the page moved past it;
    // on a narrow one (an upright phone) the pad over the settings
    val l = remember(w, h) { brushEditorLayout(w, h) }
    ScratchPad(s, vm, view, l)
    EditorHeader(s, vm, l)
    TabRail(s, vm, view, h, l)
    if (view.picker != null) Picker(s, vm, view, h, l) else Options(s, vm, view, h, l)
    view.textures?.let { TexturesSheet(s, vm, it, w, h) }
}

@Composable
private fun ScratchPad(s: Session, vm: CanvasViewModel, view: BrushEditorView, l: BrushEditorLayout) {
    val density = LocalDensity.current.density
    val pw = (l.padWidth * density).toInt().coerceAtLeast(1)
    val ph = (l.padHeight * density).toInt().coerceAtLeast(1)
    LaunchedEffect(pw, ph) {
        s.scratchResize(pw.toUInt(), ph.toUInt())
        vm.changed()
    }
    val picture = remember(view.scratchVersion, pw, ph) { s.scratchPicture()?.image() }
    Box(
        Modifier.offset(l.padX.dp, l.padY.dp).size(l.padWidth.dp, l.padHeight.dp).background(BrushColours.pad)
            .pointerInput(view.textures) {
                if (view.textures != null) return@pointerInput
                awaitEachGesture {
                    val down = awaitFirstDown()
                    s.scratchPointer(Phase.DOWN, down.position.x, down.position.y, down.pressure)
                    vm.changed()
                    var last = down.position
                    var pressure = down.pressure
                    drag(down.id) {
                        last = it.position
                        pressure = it.pressure
                        s.scratchPointer(Phase.MOVE, last.x, last.y, pressure)
                        vm.changed()
                        it.consume()
                    }
                    s.scratchPointer(Phase.UP, last.x, last.y, pressure)
                    vm.changed()
                }
            },
    ) {
        if (picture != null) Image(picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.FillBounds)
    }
}

@Composable
private fun HeaderButton(x: Float, width: Float, label: String, fill: UInt, onTap: () -> Unit) {
    val t = Look.theme
    // Done's label on the accent in the selected foreground
    val ink = if (fill == t.accent2) t.selectedForeground else t.foreground
    Box(
        Modifier.offset(x.dp, Z.editorButtonY.dp).size(width.dp, Z.editorButtonHeight.dp)
            .background(rgb(fill), RoundedCornerShape(8.dp)).tap(onTap),
        contentAlignment = Alignment.Center,
    ) { T(label, Z.editorButtonSize, rgb(ink)) }
}

@Composable
private fun EditorHeader(s: Session, vm: CanvasViewModel, l: BrushEditorLayout) {
    val t = Look.theme
    val tools = remember(vm.version) { s.toolState() }
    if (l.titleOneLine) {
        LeftAt(Z.editorTitleX, l.titleY - 15f, 220f, 30f) { T("Brush Editor", l.titleSize, BrushColours.title, FontWeight.Bold) }
    } else {
        LeftAt(Z.editorTitleX, 12.5f, 100f, 20f) { T("Brush", l.titleSize, BrushColours.title, FontWeight.Bold) }
        LeftAt(Z.editorTitleX, 33.5f, 100f, 20f) { T("Editor", l.titleSize, BrushColours.title, FontWeight.Bold) }
    }
    HeaderButton(l.doneX, l.buttonWidth, "Done", t.accent2) {
        s.closeBrushEditor(true)
        vm.changed()
    }
    HeaderButton(l.cancelX, l.buttonWidth, "Cancel", t.quietButton) {
        s.closeBrushEditor(false)
        vm.changed()
    }
    HeaderButton(l.clearX, l.buttonWidth, "Clear", t.quietButton) {
        s.clearScratch()
        vm.changed()
    }
    val mid = l.slidersY
    BarSlider(tools.size, Modifier.offset(l.padSizeX.dp, (mid - 15f).dp).size(l.padSliderWidth.dp, 30.dp)) {
        s.setBrushSize(it)
        vm.changed()
    }
    BarSlider(tools.strength, Modifier.offset(l.padStrengthX.dp, (mid - 15f).dp).size(l.padSliderWidth.dp, 30.dp)) {
        s.setBrushStrength(it)
        vm.changed()
    }
    At(l.padColourX, mid - 15f, 30f, 30f) { Canvas(Modifier.fillMaxSize()) { drawCircle(Color.White) } }
}

@Composable
private fun TabRail(s: Session, vm: CanvasViewModel, view: BrushEditorView, h: Float, l: BrushEditorLayout) {
    // it scrolls where it is taller than its room (a phone), opening on the chosen tab
    val visible = h - l.settingsTop - Z.contentTop
    val dual = view.dual != null
    val tall = brushEditorRailHeight(view.tabs.size.toUInt(), dual)
    if (tall <= visible) {
        Box(Modifier.offset(0.dp, (l.settingsTop + Z.contentTop).dp).size(l.tabRail.dp, tall.dp)) { TabRows(s, vm, view, l) }
        return
    }
    val scroll = rememberScrollState()
    val density = LocalDensity.current.density
    LaunchedEffect(view.tab, dual, visible, density) {
        scroll.scrollTo((brushEditorRailReveal(view.tabs, view.tab, dual, visible, scroll.value / density) * density).roundToInt())
    }
    Box(Modifier.offset(0.dp, l.settingsTop.dp).size(l.tabRail.dp, (h - l.settingsTop).dp).clipToBounds().verticalScroll(scroll)) {
        Box(Modifier.padding(top = Z.contentTop.dp).size(l.tabRail.dp, tall.dp)) { TabRows(s, vm, view, l) }
    }
}

/** The rail's (or sidebar's) rows, from the top of the box they are in. */
@Composable
private fun TabRows(s: Session, vm: CanvasViewModel, view: BrushEditorView, l: BrushEditorLayout) {
    val t = Look.theme
    var y = 0f
    @Composable
    fun Chip(y: Float) {
        Box(Modifier.offset(l.tabChipX.dp, (y + 1f).dp).size(l.tabChipWidth.dp, (Z.tabRow - 2f).dp).background(rgb(t.accent2), RoundedCornerShape(9.dp)))
    }
    for (tab in view.tabs) {
        val on = tab == view.tab
        val rowY = y
        if (on) Chip(rowY)
        val colour = if (on) rgb(t.selectedForeground) else BrushColours.tabLabel
        val under = if (on) rgb(t.accent2) else rgb(t.background2)
        Box(Modifier.offset(0.dp, rowY.dp).size(l.tabRail.dp, Z.tabRow.dp).tap {
            s.selectEditorTab(tab)
            vm.changed()
        })
        val label = editorTabLabel(tab)
        if (l.wide) {
            // the sidebar: the icon and its label side by side, on the row's middle
            At(l.tabIconX - 25f, rowY + Z.tabRow / 2f - 25f, 50f, 50f) { Canvas(Modifier.fillMaxSize()) { drawIcon(editorTabIcon(tab), colour, under) } }
            LeftAt(l.tabLabelX, rowY + Z.tabRow / 2f - 12f, l.tabRail - l.tabLabelX, 24f) { T(label, l.tabLabelSize, colour) }
        } else {
            At(l.tabIconX - 25f, rowY + 20.5f - 25f, 50f, 50f) { Canvas(Modifier.fillMaxSize()) { drawIcon(editorTabIcon(tab), colour, under) } }
            val lines = if (label.contains(' ') && (tab == EditorTab.DUAL_BRUSH || tab == EditorTab.COLOUR_DYNAMICS)) label.split(' ') else listOf(label)
            if (lines.size == 1) {
                At(0f, rowY + 39.75f - 8f, Z.tabRail, 16f) { T(label, Z.tabLabelSize, colour, align = TextAlign.Center, modifier = Modifier.fillMaxWidth()) }
            } else {
                lines.forEachIndexed { k, line ->
                    At(0f, rowY + 36f + k * 8f - 6f, Z.tabRail, 12f) { T(line, 8.5f, colour, align = TextAlign.Center, modifier = Modifier.fillMaxWidth()) }
                }
            }
        }
        y += Z.tabRow
        // with the dual brush on, its two brushes follow its tab
        if (tab == EditorTab.DUAL_BRUSH) y = dualRows(s, vm, view, l, y) { Chip(it) }
    }
}

/** The dual brush's two brushes' rows under its tab from [top] (with it on); the rows' bottom. */
@Composable
private fun dualRows(s: Session, vm: CanvasViewModel, view: BrushEditorView, l: BrushEditorLayout, top: Float, chip: @Composable (Float) -> Unit): Float {
    var y = top
    view.dual?.let { secondary ->
        for (second in listOf(false, true)) {
            val dy = y
            if (second == secondary) chip(dy)
            Box(Modifier.offset(0.dp, dy.dp).size(l.tabRail.dp, Z.tabRow.dp).tap {
                s.selectDualBrush(second)
                vm.changed()
            })
            At(l.tabIconX - 14f, dy + Z.tabRow / 2f - 14f, 28f, 28f) { Canvas(Modifier.fillMaxSize()) { drawCircle(Color.White) } }
            y += Z.tabRow
        }
    }
    return y
}

@Composable
private fun Options(s: Session, vm: CanvasViewModel, view: BrushEditorView, h: Float, l: BrushEditorLayout) {
    val cards = remember(vm.version) { s.brushEditorCards() }
    val scroll = rememberScrollState()
    LaunchedEffect(view.tab) { scroll.scrollTo(0) }
    Column(
        Modifier.offset(l.optionsX.dp, l.settingsTop.dp).size(l.optionsWidth.dp, (h - l.settingsTop).dp).verticalScroll(scroll)
            .padding(top = Z.contentTop.dp, start = (Z.cardX - Z.optionsX).dp),
    ) {
        for (card in cards) {
            Card(s, vm, card, l.cardWidth)
            Spacer(Modifier.height(Z.cardGap.dp))
        }
    }
}

@Composable
private fun Card(s: Session, vm: CanvasViewModel, card: EditorCard, width: Float) {
    Column(
        Modifier.width(width.dp).height(card.height.dp).background(rgb(Look.theme.background4), RoundedCornerShape(Z.cardRadius.dp))
            .padding(vertical = Z.cardPad.dp),
    ) {
        card.title?.let {
            Box(Modifier.fillMaxWidth().height(Z.cardTitle.dp).padding(start = Z.cardInset.dp), contentAlignment = Alignment.CenterStart) {
                T(it, Z.titleSize, BrushColours.label, FontWeight.SemiBold)
            }
        }
        for (row in card.rows) EditorRowView(s, vm, row)
    }
}

@Composable
private fun EditorRowView(s: Session, vm: CanvasViewModel, row: EditorRow) {
    val t = Look.theme
    val inset = Z.cardInset
    val rowModifier = Modifier.fillMaxWidth().height(row.height.dp)
    when (val kind = row.kind) {
        is RowKind.Slider -> {
            val control by rememberUpdatedState(row.control)
            // the thumb grows while a press holds it and shrinks back after (frames kept coming)
            var dragging by remember { mutableStateOf(false) }
            var since by remember { mutableDoubleStateOf(Double.NEGATIVE_INFINITY) }
            var clock by remember { mutableDoubleStateOf(nowSeconds()) }
            val seconds = remember { cardSizes().sliderKnobSeconds }
            LaunchedEffect(dragging, since) {
                if (since.isFinite()) {
                    do {
                        withFrameNanos { clock = it / 1e9 }
                    } while (clock - since < seconds)
                }
            }
            Box(rowModifier) {
                Box(Modifier.fillMaxWidth().height(44.dp).padding(horizontal = inset.dp), contentAlignment = Alignment.CenterStart) {
                    T(row.label, Z.labelSize, BrushColours.label)
                }
                Canvas(
                    Modifier.fillMaxSize().pointerInput(Unit) {
                        // a press jumps the thumb to the finger and holds it: finer up or down from the
                        // track (the core's grip); let go, the value of the lift's last moment dropped
                        awaitEachGesture {
                            val down = awaitFirstDown()
                            val u = density
                            val x0 = inset
                            val length = (size.width / u - 2 * inset).coerceAtLeast(1f)
                            val start = ((down.position.x / u - x0) / length).coerceIn(0f, 1f)
                            var grip = sliderGrip(start, 0f, nowSeconds())
                            dragging = true
                            since = nowSeconds()
                            s.setEditorSlider(control, start)
                            vm.changed()
                            val released = drag(down.id) {
                                grip = sliderFollowAlong(grip, x0, length, it.position.x / u, it.position.y / u - 43.5f, nowSeconds())
                                s.setEditorSlider(control, grip.t)
                                vm.changed()
                                it.consume()
                            }
                            if (released) {
                                val kept = sliderLift(grip, nowSeconds(), down.type == PointerType.Stylus)
                                if (kept != grip.t) {
                                    s.setEditorSlider(control, kept)
                                    vm.changed()
                                }
                            }
                            dragging = false
                            since = nowSeconds()
                        }
                    },
                ) {
                    val u = density
                    val x0 = inset * u
                    val x1 = size.width - inset * u
                    val y = 43.5f * u
                    val x = x0 + (x1 - x0) * kind.position.coerceIn(0f, 1f)
                    drawRoundRect(BrushColours.track, Offset(x0, y - 2 * u), Size(x1 - x0, 4 * u), CornerRadius(2 * u))
                    drawRoundRect(rgb(t.sliderFill), Offset(x0, y - 2 * u), Size(x - x0, 4 * u), CornerRadius(2 * u))
                    drawCircle(rgb(t.thumb), sliderKnobSize(dragging, since, clock) / 2f * u, Offset(x, y))
                }
                // the value types (a tap on it), as on every inspector slider: what was typed is
                // taken in the units it shows in; over the track's touches, beside the label
                Box(Modifier.fillMaxWidth().height(44.dp).padding(horizontal = inset.dp), contentAlignment = Alignment.CenterEnd) {
                    val style = TextStyle(color = BrushColours.label, fontSize = units(Z.valueSize), fontFamily = Look.family, textAlign = TextAlign.End)
                    TypedValue(kind.text, style, { typed -> if (s.typeEditorSlider(control, typed)) vm.changed() }, Modifier.size(132.dp, 30.dp)) {
                        T(kind.text, Z.valueSize, BrushColours.label, align = TextAlign.End, modifier = Modifier.fillMaxWidth())
                    }
                }
            }
        }
        is RowKind.Toggle -> Row(rowModifier.tap {
            s.setEditorToggle(row.control, !kind.on)
            vm.changed()
        }.padding(horizontal = inset.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { T(row.label, Z.labelSize, BrushColours.label) }
            Canvas(Modifier.size(51.dp, 31.dp)) {
                drawRoundRect(if (kind.on) rgb(t.accent1) else BrushColours.toggleOff, cornerRadius = CornerRadius(size.height / 2))
                val r = 13.5f * density
                val x = if (kind.on) size.width - size.height / 2 else size.height / 2
                drawCircle(Color.White, r, Offset(x, size.height / 2))
            }
        }
        is RowKind.Choice -> Row(rowModifier.tap {
            s.openEditorPicker(row.control)
            vm.changed()
        }.padding(start = inset.dp, end = (inset - 5f).dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { T(row.label, Z.labelSize, BrushColours.label) }
            T(kind.value, Z.choiceSize, rgb(t.foreground))
            Canvas(Modifier.size(25.dp)) { drawIcon(Icon.CHEVRON, BrushColours.title, rgb(t.background4)) }
        }
        is RowKind.Segments -> Box(rowModifier.padding(horizontal = inset.dp), contentAlignment = Alignment.Center) {
            Row(Modifier.fillMaxWidth().height(32.dp).background(BrushColours.segments, RoundedCornerShape(8.dp)).padding(2.dp)) {
                kind.labels.forEachIndexed { i, label ->
                    val on = i.toUInt() == kind.chosen
                    Box(
                        Modifier.weight(1f).fillMaxHeight().background(if (on) BrushColours.segment else Color.Transparent, RoundedCornerShape(6.dp)).tap {
                            if (!on) {
                                s.setEditorSegment(row.control, i.toUInt())
                                vm.changed()
                            }
                        },
                        contentAlignment = Alignment.Center,
                    ) { T(label, 13f, rgb(t.text), if (on) FontWeight.SemiBold else FontWeight.Normal) }
                }
            }
        }
        is RowKind.Texture -> {
            val density = LocalDensity.current.density
            val picture = remember(kind.id) { BrushPictures.texture(s, kind.id, (Z.texturePreview * density).toInt()) }
            val sort = (row.control as? Control.Texture)?.kind ?: TextureKind.SHAPE
            Box(rowModifier.tap {
                s.openTextures(sort)
                vm.changed()
            }, contentAlignment = Alignment.Center) {
                if (picture != null) {
                    Image(picture, null, Modifier.size(Z.texturePreview.dp), contentScale = ContentScale.FillBounds, colorFilter = ColorFilter.tint(rgb(t.foreground), androidx.compose.ui.graphics.BlendMode.Modulate))
                }
            }
        }
        is RowKind.Text -> {
            var renaming by remember { mutableStateOf<String?>(null) }
            Row(rowModifier.tap { if (renaming == null) renaming = kind.value }.padding(horizontal = inset.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) { T(row.label, Z.labelSize, BrushColours.label) }
                val name = renaming
                if (name == null) {
                    T(kind.value, 15f, rgb(t.foreground))
                } else {
                    // the tap that opens it brings the keyboard (it opened without, so what was
                    // typed went to the editor's key shortcuts and a press outside ended nothing)
                    val focus = remember { FocusRequester() }
                    LaunchedEffect(Unit) { focus.requestFocus() }
                    EndCaretField(
                        name,
                        { renaming = it },
                        Modifier.width(180.dp).focusRequester(focus),
                        singleLine = true,
                        textStyle = TextStyle(color = rgb(t.foreground), fontSize = units(15f), fontFamily = Look.family, textAlign = TextAlign.End),
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                        // kept when typing ends: Done, a press outside it
                        onEnd = {
                            renaming?.let { s.renameEditedBrush(it) }
                            renaming = null
                            vm.changed()
                        },
                    )
                }
            }
        }
        is RowKind.Button -> {
            val context = LocalContext.current
            Box(rowModifier.padding(horizontal = inset.dp, vertical = 3.dp)) {
                Box(
                    Modifier.fillMaxSize().background(BrushColours.actionButton, RoundedCornerShape(8.dp)).tap {
                        when (row.control) {
                            is Control.Reset -> s.resetEditedBrush()
                            is Control.Share -> shareBrush(s, context)
                            else -> {}
                        }
                        vm.changed()
                    },
                    contentAlignment = Alignment.Center,
                ) { T(row.label, 16f, BrushColours.actionText) }
            }
        }
    }
}

/** Share: the edited brush's file handed to the system's share sheet. */
private fun shareBrush(s: Session, context: android.content.Context) {
    val bytes = s.editedBrushFile() ?: return
    val name = s.brushEditor()?.name ?: "Brush"
    val dir = File(context.cacheDir, "export").apply { mkdirs() }
    val file = File(dir, name.replace(Regex("[\\\\/:*?\"<>|]"), "_") + ".tsbrush")
    try {
        file.writeBytes(bytes)
        val uri = FileProvider.getUriForFile(context, context.packageName + ".files", file)
        val send = android.content.Intent(android.content.Intent.ACTION_SEND).putExtra(android.content.Intent.EXTRA_STREAM, uri)
        send.type = "application/octet-stream"
        send.addFlags(android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
        context.startActivity(io.github.artcraftandroid.tooncraft.canvas.ShareSheet.of(context, send))
    } catch (e: Exception) {
        io.github.artcraftandroid.tooncraft.RunLog.failed("sharing the brush", e)
    }
}

/** A picker's list in place of the options column, with its back button. */
@Composable
private fun Picker(s: Session, vm: CanvasViewModel, view: BrushEditorView, h: Float, l: BrushEditorLayout) {
    val t = Look.theme
    Column(Modifier.offset(l.optionsX.dp, l.pickerTop.dp).size(l.optionsWidth.dp, (h - l.pickerTop).dp).background(rgb(t.background2)).blockTouches()) {
        Row(
            Modifier.fillMaxWidth().height(Z.editorHeader.dp).background(rgb(t.background3)).tap {
                s.openEditorPicker(null)
                vm.changed()
            },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Canvas(Modifier.padding(start = 1.dp).size(40.dp)) { drawIcon(Icon.BACK, BrushColours.libraryText, rgb(t.background3)) }
            T("Properties", Z.pickerBackSize, BrushColours.libraryText)
        }
        Column(Modifier.verticalScroll(rememberScrollState())) {
            var index = 0u
            for (group in view.pickerGroups) {
                group.title?.let {
                    Box(Modifier.fillMaxWidth().height(39.5.dp).padding(start = 17.dp, top = 12.dp), contentAlignment = Alignment.CenterStart) {
                        T(it, 13.5f, BrushColours.heading)
                    }
                    Box(Modifier.fillMaxWidth().height(1.dp).background(rgb(t.background4)))
                }
                group.items.forEachIndexed { k, item ->
                    val i = index
                    val on = view.pickerChosen == i
                    val under = if (on) BrushColours.pickerSelected else rgb(t.background3)
                    val icon = group.icons.getOrNull(k)
                    Row(
                        Modifier.fillMaxWidth().height(Z.pickerRow.dp).background(under).tap {
                            s.chooseInEditorPicker(i)
                            vm.changed()
                        }.padding(start = Z.pickerInset.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        // a style's picture first (the line's caps and joins), then its name
                        if (icon != null) {
                            Box(Modifier.size(Z.pickerIconBox.dp), contentAlignment = Alignment.Center) {
                                Canvas(Modifier.size(Z.pickerIcon.dp)) { drawIcon(icon, rgb(t.text), under) }
                            }
                            Box(Modifier.size(Z.pickerIconGap.dp))
                        }
                        T(item, Z.pickerLabelSize, rgb(t.text))
                    }
                    Box(Modifier.fillMaxWidth().height(1.dp).background(rgb(t.background4)))
                    index++
                }
            }
        }
    }
}

/**
 * The textures sheet from the bottom: Shape | Grain, search, a grid of pictures. Select turns taps
 * into selecting (a check circle on each picture, the selected lit) and brings up a bar whose
 * Delete (imported pictures only) asks first; the sheet stays open after.
 */
@Composable
private fun TexturesSheet(s: Session, vm: CanvasViewModel, kind: TextureKind, w: Float, h: Float) {
    val t = Look.theme
    val top = Z.sheetTop
    val selecting = remember(vm.version) { s.texturesSelecting() }
    val selected = remember(vm.version) { s.selectedTextures() }
    var asking by remember { mutableStateOf<List<String>?>(null) }
    // "+": pictures from the photo picker or the files, taken in as the tab's kind
    var addMenu by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    val context = LocalContext.current
    val take = { uris: List<android.net.Uri> ->
        if (uris.isNotEmpty()) {
            val (files, unread) = readPicked(context, uris)
            val report = s.importTextures(kind, files)
            val lines = unread + report.failed
            if (lines.isNotEmpty()) problem = lines.joinToString("\n")
            vm.changed()
        }
    }
    val photos = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia()) { take(it) }
    val documents = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { take(it) }
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = t.dim.toFloat() / 255f)).tap {
        s.openTextures(null)
        vm.changed()
    })
    Box(
        Modifier.offset(0.dp, top.dp).size(w.dp, (h - top).dp)
            .background(rgb(t.background3), RoundedCornerShape(topStart = Z.sheetRadius.dp, topEnd = Z.sheetRadius.dp)).blockTouches(),
    )
    Box(
        Modifier.offset((w - 160f).dp, top.dp).size(100.dp, 50.dp).tap {
            s.setTexturesSelecting(!selecting)
            vm.changed()
        },
        contentAlignment = Alignment.CenterEnd,
    ) { T(if (selecting) "Done" else "Select", 16f, rgb(t.sheetLabel)) }
    At(w - 50f, top, 50f, 50f) {
        Canvas(Modifier.fillMaxSize().tap { addMenu = !addMenu }) { drawIcon(Icon.ADD, rgb(t.sheetLabel), rgb(t.background3)) }
    }
    LeftAt(30f, top + 48.5f, 200f, 40f) { T("Textures", Z.sheetTitleSize, rgb(t.foreground), FontWeight.Bold) }
    // the tabs centred, or (a narrow screen) kept clear of the title
    val titleMeasurer = rememberTextMeasurer()
    val unitPx = androidx.compose.ui.platform.LocalDensity.current.density
    val titleStyle = TextStyle(fontSize = units(Z.sheetTitleSize), fontFamily = Look.family, fontWeight = FontWeight.Bold)
    val tabsAt = sheetTabs(w, 30f + titleMeasurer.measure("Textures", titleStyle).size.width / unitPx)
    Row(
        Modifier.offset(tabsAt.x.dp, (top + 57.5f).dp).size(tabsAt.width.dp, 32.dp)
            .background(BrushColours.segments, RoundedCornerShape(8.dp)).padding(2.dp),
    ) {
        listOf(TextureKind.SHAPE to "Shape", TextureKind.GRAIN to "Grain").forEach { (k, label) ->
            val on = k == kind
            Box(
                Modifier.weight(1f).fillMaxHeight().background(if (on) BrushColours.segment else Color.Transparent, RoundedCornerShape(6.dp)).tap {
                    if (!on) {
                        s.openTextures(k)
                        vm.changed()
                    }
                },
                contentAlignment = Alignment.Center,
            ) { T(label, 13f, rgb(t.text), if (on) FontWeight.SemiBold else FontWeight.Normal) }
        }
    }
    Box(Modifier.offset(30.dp, (top + Z.sheetSearchY).dp).size((w - 60f).dp, 36.dp).background(BrushColours.search, RoundedCornerShape(10.dp))) {
        Canvas(Modifier.padding(start = 0.dp).size(36.dp)) { drawIcon(Icon.SEARCH, rgb(t.secondaryLabel), BrushColours.search) }
        // the search: the pictures whose names hold what is typed
        val typed = remember(vm.version) { s.textureSearch() }
        EndCaretField(
            typed,
            {
                s.setTextureSearch(it)
                vm.changed()
            },
            Modifier.padding(start = 36.dp, end = 8.dp).fillMaxWidth().align(Alignment.CenterStart),
            singleLine = true,
            textStyle = TextStyle(color = rgb(t.foreground), fontSize = units(16.5f), fontFamily = Look.family),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            cursorBrush = androidx.compose.ui.graphics.SolidColor(rgb(t.foreground)),
        )
    }
    val list = remember(kind, vm.version) { s.textures(kind) }
    val density = LocalDensity.current.density
    val px = (Z.sheetPreview * density).toInt()
    val gridTop = top + Z.sheetGridY - 10f
    Column(Modifier.offset(0.dp, gridTop.dp).size(w.dp, (h - gridTop).dp).clip(RoundedCornerShape(0.dp)).verticalScroll(rememberScrollState()).padding(top = 10.dp)) {
        val grid = remember(w) { textureGrid(w) }
        list.chunked(grid.columns.toInt()).forEach { rowItems ->
            Row(Modifier.height(Z.sheetRowPitch.dp)) {
                rowItems.forEachIndexed { col, tex ->
                    val x = Z.sheetCellX + col * grid.pitch
                    val prevX = if (col == 0) 0f else Z.sheetCellX + (col - 1) * grid.pitch + Z.sheetPreview
                    Spacer(Modifier.width((x - prevX).dp))
                    val on = selecting && tex.id in selected
                    Column(Modifier.width(Z.sheetPreview.dp).tap {
                        if (selecting) s.toggleTexture(tex.id) else s.pickTexture(kind, tex.id)
                        vm.changed()
                    }) {
                        val picture = BrushPictures.texture(s, tex.id, px)
                        Box(Modifier.size(Z.sheetPreview.dp).let { if (on) it.border(Z.sheetSelectedBorder.dp, rgb(t.accent1)) else it }) {
                            if (picture != null) Image(picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.FillBounds)
                            if (selecting) CheckCircle(Z.sheetPreview / 2f, Z.sheetPreview - Z.sheetCheckAbove, on)
                        }
                        Box(Modifier.fillMaxWidth().height(58.5.dp), contentAlignment = Alignment.CenterStart) {
                            T(tex.name, Z.sheetNameSize, rgb(t.foreground))
                        }
                    }
                }
            }
        }
    }
    if (selecting) {
        // the bar along the sheet's bottom: Delete at its right end, greyed with nothing deletable
        val k = Look.projects
        val bar = Z.sheetBar
        Box(Modifier.offset(0.dp, (h - bar).dp).size(w.dp, bar.dp).background(rgb(k.bar)).blockTouches())
        val enabled = remember(vm.version) { s.canDeleteTextures() }
        Box(
            Modifier.offset((w - 90f).dp, (h - bar).dp).size(90.dp, bar.dp).clickable(enabled = enabled) {
                asking = s.takeTextureSelection()
                vm.changed()
            },
            contentAlignment = Alignment.Center,
        ) { T("Delete", Projects.sizes.selectTextSize, rgb(if (enabled) k.barText else k.barTextDisabled)) }
    }
    if (addMenu) {
        TextureAddMenu(w, w - 25f, top + 44f, onClose = { addMenu = false }) { item ->
            addMenu = false
            if (item == ClipAddItem.IMPORT_PHOTOS) {
                photos.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
            } else {
                documents.launch(arrayOf("image/*"))
            }
        }
    }
    problem?.let { lines ->
        Alert(w, h, "Textures", lines, listOf("OK" to false)) {
            problem = null
            vm.changed()
        }
    }
    asking?.let { ids ->
        val ask = s.deleteTexturesConfirm()
        Alert(w, h, ask.title, ask.message, listOf("Cancel" to false, ask.confirm to true)) { choice ->
            asking = null
            if (choice == 1) s.deleteTextures(ids)
            vm.changed()
        }
    }
}

/** The textures sheet's "+" menu under its button ([anchorX], [anchorY] its bottom middle): Import from Photos, Import from Files. */
@Composable
private fun TextureAddMenu(w: Float, anchorX: Float, anchorY: Float, onClose: () -> Unit, onPick: (ClipAddItem) -> Unit) {
    val k = Look.projects
    val z = Projects.sizes
    val lz = remember { librarySizes() }
    Box(Modifier.fillMaxSize().tap(onClose))
    val rows = textureAddMenu()
    val height = 2 * lz.menuPad + rows.size * lz.menuRow
    val right = maxOf(w - 9.5f, anchorX + 20f)
    val left = right - lz.menuWidth
    val top = anchorY + z.arrow
    CardWithArrow(left, top, lz.menuWidth, height, anchorX, anchorY)
    var y = top + lz.menuPad
    for (item in rows) {
        val rowY = y
        At(left, rowY, lz.menuWidth, lz.menuRow) { Box(Modifier.fillMaxSize().tap { onPick(item) }) }
        val icon = if (item == ClipAddItem.IMPORT_PHOTOS) Icon.EXPORT_IMAGE else Icon.EXPORT_PROJECT
        At(left + lz.menuIconX - 25f, rowY + lz.menuRow / 2f - 25f, 50f, 50f) {
            Canvas(Modifier.fillMaxSize()) { drawIcon(icon, rgb(k.title), rgb(k.background)) }
        }
        TextAt(left + lz.menuLabelX, rowY + lz.menuRow / 2f, clipAddLabel(item), lz.menuTextSize, rgb(k.title), width = lz.menuWidth - lz.menuLabelX)
        y += lz.menuRow
    }
}
