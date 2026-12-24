package io.github.artcraftandroid.tooncraft.ui

import android.app.Activity
import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draganddrop.DragAndDropEvent
import androidx.compose.ui.draganddrop.DragAndDropTarget
import androidx.compose.ui.draganddrop.toAndroidDragEvent
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import io.github.artcraftandroid.tooncraft.canvas.CanvasSurfaceView
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import androidx.compose.ui.input.pointer.PointerType
import io.github.artcraftandroid.tooncraft.core.BarSliderLift
import io.github.artcraftandroid.tooncraft.core.Bounds
import io.github.artcraftandroid.tooncraft.core.EditorPart
import io.github.artcraftandroid.tooncraft.core.GuideMenu
import io.github.artcraftandroid.tooncraft.core.barSliderFollow
import io.github.artcraftandroid.tooncraft.core.barSliderGrip
import io.github.artcraftandroid.tooncraft.core.barSliderKnobX
import io.github.artcraftandroid.tooncraft.core.barSliderLift
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.Notice
import io.github.artcraftandroid.tooncraft.core.noticeEase
import io.github.artcraftandroid.tooncraft.core.RowAction
import io.github.artcraftandroid.tooncraft.core.TimelineMenuKind
import io.github.artcraftandroid.tooncraft.core.drawingActionLabel
import io.github.artcraftandroid.tooncraft.core.editorMenu
import io.github.artcraftandroid.tooncraft.core.forcedFullscreen
import io.github.artcraftandroid.tooncraft.core.forcedFullscreenAlert
import io.github.artcraftandroid.tooncraft.core.editorMenuCard
import io.github.artcraftandroid.tooncraft.core.wideBarWords
import io.github.artcraftandroid.tooncraft.core.keyMenuActionLabel
import io.github.artcraftandroid.tooncraft.core.keyRowActionLabel
import io.github.artcraftandroid.tooncraft.core.rowActionIcon
import io.github.artcraftandroid.tooncraft.core.rowActionLabel
import io.github.artcraftandroid.tooncraft.core.rowAddLabel
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.SymbolPath
import io.github.artcraftandroid.tooncraft.core.crumbLayout
import io.github.artcraftandroid.tooncraft.core.editorSides
import io.github.artcraftandroid.tooncraft.core.hierarchySizes
import io.github.artcraftandroid.tooncraft.core.Shortcut
import io.github.artcraftandroid.tooncraft.core.TimelineInfo
import io.github.artcraftandroid.tooncraft.core.ToolState
import io.github.artcraftandroid.tooncraft.core.liquifyOptionLeft
import io.github.artcraftandroid.tooncraft.core.barLooks
import io.github.artcraftandroid.tooncraft.core.otherBarContent
import io.github.artcraftandroid.tooncraft.core.scrollWithin
import io.github.artcraftandroid.tooncraft.core.resetTimelineHeightLabel
import io.github.artcraftandroid.tooncraft.core.timelineHeightDragged
import io.github.artcraftandroid.tooncraft.core.toolBarContent
import io.github.artcraftandroid.tooncraft.core.toolIcon
import io.github.artcraftandroid.tooncraft.core.tools

/** The popovers the bars open. */
enum class Popover { MENU, FPS, ONION, LOOP, COLOUR, ROW_MENU, KEY_ROW_MENU, KEY_MENU, ADD_ROW_MENU, DRAWING_MENU, SCENES, BRUSHES, EASING, SCALING_MODES, RESIZING_FILTERS, SELECTION_MODES, SELECTION_MORE, SOFT_EDGE, ADD_SHAPE, PATH_MODES, LIQUIFY, ADD_MESH, HIERARCHY, CELL_MENU, CURSOR_MENU, MARKER_INFO, EFFECT_MENU, TIMELINE_HEIGHT }

/**
 * Keeps touches on the bars, panels, cards and sheets from reaching what is under them (the canvas,
 * the timeline): being there is enough, as only the topmost of overlapping siblings gets a touch.
 * Presses, lets-go, hovers and the wheel are taken too, so nothing round it starts on them; a held
 * finger's moves are left alone ([blocksChange]): taken here, after what lies on it saw them, they
 * would call off its lists' drags and its rows' taps (a list on a page never scrolled).
 */
fun Modifier.blockTouches(): Modifier = pointerInput(Unit) {
    awaitPointerEventScope {
        while (true) {
            awaitPointerEvent().changes.forEach { if (blocksChange(it.pressed, it.previousPressed)) it.consume() }
        }
    }
}

/** Whether [blockTouches] takes a change: everything but a held finger's (or pen's) move. */
fun blocksChange(pressed: Boolean, previousPressed: Boolean): Boolean = !(pressed && previousPressed)

/**
 * The editor: the canvas (drawn by the core into a surface) with the top bar, the tool bar, the
 * right bar and the timeline over it. Sizes and colours are the core's; what each control does is
 * the core's.
 */
@Composable
fun EditorScreen(vm: CanvasViewModel) {
    val s = vm.session
    val version = vm.version
    val tl = remember(version) { s.timeline() }
    val tools = kept(remember(version) { s.toolState() })
    // which of the parts that mostly don't show do (one question for them all)
    val parts = remember(version) { s.partsShown() }
    var labels by remember { mutableStateOf(false) }
    var fullscreen by vm::fullscreen
    var layersOpen by remember { mutableStateOf(false) }
    var propertiesOpen by remember { mutableStateOf(false) }
    var propertiesTab by remember { mutableIntStateOf(0) }
    // the Edit Guides page (opened by the menu or its key) shows in the Properties column
    LaunchedEffect(vm.version) { if (s.editingGuides()) propertiesOpen = true }
    // so does the crop tool's (taken up from Settings › Info's Crop)
    LaunchedEffect(vm.version) { if (s.cropping()) propertiesOpen = true }
    // a scene opened from the scenes popover: the editor comes up afresh, the panels closed (the
    // core collapses the timeline)
    var openings by remember { mutableStateOf(tl.sceneOpenings) }
    if (tl.sceneOpenings != openings) {
        openings = tl.sceneOpenings
        layersOpen = false
        propertiesOpen = false
    }
    var popover by remember { mutableStateOf<Popover?>(null) }
    // the top bar's Size or Strength slider's preview while open
    var sliderPreview by remember { mutableStateOf<SliderPreviewAt?>(null) }
    // the Add Audio alert (Add Layer › Audio)
    var addAudio by remember { mutableStateOf(false) }
    var addMedia by remember { mutableStateOf<io.github.artcraftandroid.tooncraft.core.RowAddItem?>(null) }
    var anchor by remember { mutableStateOf(Offset.Zero) }
    var menuRow by remember { mutableStateOf(0) }
    // the timeline's hierarchy button's top middle, where the Transform Hierarchy popover points
    var hierarchyButton by remember { mutableStateOf(Offset.Zero) }
    var renamingRow by remember { mutableStateOf<Pair<Int, String>?>(null) }
    // the frame markers' popovers: the marker whose info is open and where it points (it stays
    // there), one Set Marker just made (waiting to be laid out, and whether it is the scene's first),
    // the info to open again once the colour picker from its swatch closes
    var markerIndex by remember { mutableStateOf<UInt?>(null) }
    var markerAnchor by remember { mutableStateOf(Offset.Zero) }
    var pendingInfo by remember { mutableStateOf<Pair<UInt, Boolean>?>(null) }
    var markerBack by remember { mutableStateOf<UInt?>(null) }
    // the Effects card's menu: the row's or the drawing layer's effects, from the header or a row
    var effectMenu by remember { mutableStateOf<Pair<Boolean, Boolean>?>(null) }
    val t = Look.theme
    val z = Look.sizes
    // the system's Back: an open popover closes, else the editor goes back to the projects (the
    // project saved) rather than leaving the app (the sheets over the editor take it first)
    BackHandler {
        s.noteBack("Back")
        if (popover != null) popover = null else if (s.colourPanelFloating()) s.closeColourPanel() else vm.toProjects()
        vm.changed()
    }

    // the colour picker floating as a panel (dragged off its button): shown whatever else is open
    val colourFloating = parts.shows(EditorPart.COLOUR_PANEL)
    val colourShown = popover == Popover.COLOUR || colourFloating
    LaunchedEffect(colourFloating, popover) {
        if (colourFloating && popover == Popover.COLOUR) popover = null
    }
    // closing the colour picker adds the colour it ends on to the recent ones
    var colourWasOpen by remember { mutableStateOf(false) }
    LaunchedEffect(colourShown) {
        if (colourWasOpen && !colourShown) {
            s.colourPickerClosed()
            vm.changed()
            // opened from a marker's info: back to it
            val back = markerBack
            markerBack = null
            if (back != null && popover == null) {
                markerIndex = back
                popover = Popover.MARKER_INFO
            }
        }
        colourWasOpen = colourShown
    }

    // the Help card (the menu's Help), as the projects screen shows it
    var helpOpen by remember { mutableStateOf(false) }

    // what shows open, told to the log (the core tells what changed); nothing once the editor goes
    LaunchedEffect(popover, layersOpen, propertiesOpen, helpOpen, vm.settingsTab, vm.exporting, vm.clipLibrary, vm.helpPage, vm.helpAsking, vm.saveTrouble, vm.keptAside, vm.canvasTrouble, fullscreen) {
        s.interfaceShown(listOfNotNull(
            popover?.name,
            "layers panel".takeIf { layersOpen },
            "properties panel".takeIf { propertiesOpen },
            "help card".takeIf { helpOpen },
            vm.settingsTab?.let { "settings ${it.name}" },
            "export page".takeIf { vm.exporting },
            "library".takeIf { vm.clipLibrary },
            vm.helpPage?.let { "help page $it" },
            "review question".takeIf { vm.helpAsking },
            "save trouble alert".takeIf { vm.saveTrouble != null },
            "work set aside alert".takeIf { vm.keptAside != null },
            "canvas trouble alert".takeIf { vm.canvasTrouble != null },
            "full screen".takeIf { fullscreen },
        ))
    }
    DisposableEffect(s) { onDispose { s.interfaceShown(emptyList()) } }
    LaunchedEffect(version) {
        vm.lookForCanvasTrouble()
    }

    // a Liquify stroke goes on while the pen rests, and the canvas glides after a two-finger
    // gesture: the frames step them
    val liquifying = remember(version) { s.wantsFrames() }
    LaunchedEffect(liquifying) {
        while (liquifying) {
            withFrameNanos { }
            if (s.tick()) vm.changed()
            if (!s.wantsFrames()) {
                vm.changed()
                break
            }
        }
    }

    // playback steps on every frame the display shows
    LaunchedEffect(tl.playing) {
        while (tl.playing) {
            withFrameNanos { }
            if (s.tick()) vm.changed()
            if (!s.isPlaying()) {
                vm.changed()
                break
            }
        }
    }

    // files dragged in from another app: taken in as the Library's Import from Files takes the
    // files picked
    val context = LocalContext.current
    val drops = remember(vm) {
        object : DragAndDropTarget {
            override fun onDrop(event: DragAndDropEvent): Boolean {
                val drag = event.toAndroidDragEvent()
                val clip = drag.clipData ?: return false
                val uris = (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
                if (uris.isEmpty() || s.importing()) return false
                val permissions = (context as? Activity)?.requestDragAndDropPermissions(drag)
                importDropped(context, s, vm, uris) { permissions?.release() }
                return true
            }
        }
    }

    // a press outside a field whose typing is kept (an effect's or the Transform card's) ends it
    val typing = LocalTypingWatch.current
    val focusManager = androidx.compose.ui.platform.LocalFocusManager.current
    // the editor moves up while a field it holds is typed into and the keyboard would cover it (a
    // row's name: GitHub #94), the field's bottom kept just above the keyboard; back down as typing
    // ends (the core's rule and time)
    val units = LocalDensity.current
    val keyboardTop = androidx.compose.ui.platform.LocalView.current.rootView.height - keyboardComing(units)
    val fieldBottom = typing?.fieldBottom
    val editorTop = typing?.watched?.takeIf { it.isAttached }?.positionInWindow()?.y
    val wantedLift = if (fieldBottom != null && editorTop != null) {
        io.github.artcraftandroid.tooncraft.core.keyboardLift(fieldBottom / units.density, (keyboardTop - editorTop) / units.density)
    } else {
        0f
    }
    val lift by androidx.compose.animation.core.animateFloatAsState(
        wantedLift,
        tween((io.github.artcraftandroid.tooncraft.core.keyboardLiftSeconds() * 1000f).toInt()),
        label = "keyboard lift",
    )
    BoxWithConstraints(
        Modifier.fillMaxSize().background(rgb(t.background0))
            .dragAndDropTarget(shouldStartDragAndDrop = { true }, target = drops)
            .then(if (typing != null) Modifier.endsTypingOnPressOutside(typing, focusManager) else Modifier)
            .offset {
                val px = kotlin.math.round(lift * density)
                typing?.applied = px
                androidx.compose.ui.unit.IntOffset(0, -px.toInt())
            }
    ) {
        val w = maxWidth.value
        val h = maxHeight.value
        val density = LocalDensity.current.density
        // a split or floating window too small for the editor holds it in fullscreen (the core's rule)
        val activity = androidx.activity.compose.LocalActivity.current
        val forced = forcedFullscreen(w, h, activity?.isInMultiWindowMode == true)
        val full = fullscreen || forced
        var tooSmall by remember { mutableStateOf(false) }
        val keyRows = remember(version, tl.keyframeMode) { if (tl.keyframeMode) s.keyLines().toInt() else 0 }
        // dragged by its header, as tall as the clip keeps it (within the editor's room)
        val timelineH = if (full) 0f else timelineHeightDragged((tl.rows.size + 1).toUInt(), keyRows.toUInt(), tl.markers.isNotEmpty(), tl.expanded, tl.draggedHeight, h)
        val bar = if (full) 0f else z.topBar
        val side = if (full) 0f else z.sideBar
        SideEffect {
            // a new size or bars refit the canvas: what is drawn over it follows
            val before = s.viewMap()
            s.setViewport(w * density, h * density, density, side * density, bar * density, side * density, timelineH * density)
            if (s.viewMap() != before) vm.changed()
        }
        // the keyboard over the text being typed into: the canvas moves up to keep it in sight
        val keyboard = androidx.compose.foundation.layout.WindowInsets.ime.getBottom(LocalDensity.current)
        SideEffect {
            val before = s.viewMap()
            s.setKeyboardCover(keyboard.toFloat())
            if (s.viewMap() != before) vm.changed()
        }
        // the side bars scroll when they don't fit between the top bar and the timeline
        val barH = (h - bar - timelineH).coerceAtLeast(0f)
        var toolScroll by remember { mutableFloatStateOf(0f) }
        var otherScroll by remember { mutableFloatStateOf(0f) }

        val canvasView = remember { mutableStateOf<CanvasSurfaceView?>(null) }
        AndroidView(factory = { CanvasSurfaceView(it, vm).also { v -> canvasView.value = v } }, modifier = Modifier.fillMaxSize())
        // the surround and the page over the canvas's window until it shows a frame of its own (an
        // empty window shows black while the GPU starts)
        CanvasCoverOverlay(s, vm)
        // the keyboard follows the text being edited (shown, told of changes, gone with the editing)
        LaunchedEffect(version) { canvasView.value?.inputChanged() }
        CanvasOverlays(s, vm, bar, side, w - 2 * side)
        // the brush's outline while drawing or while a pen hovers
        BrushCursorOverlay(s, vm)
        // the speaker, fullscreen too (with the bars hidden the sound plays on)
        SoundSpeaker(s, parts.shows(EditorPart.SOUND))

        if (full) {
            At(w - z.fullscreen - z.fullscreenInset, z.fullscreenInset, z.fullscreen, z.fullscreen) {
                Canvas(
                    Modifier.fillMaxSize().background(rgb(t.background4).copy(alpha = 0.5f), RoundedCornerShape(8.dp))
                        .clickable { if (forced) tooSmall = true else fullscreen = false },
                ) { drawIcon(Icon.FULLSCREEN, rgb(t.foreground).copy(alpha = 0.5f), Color.Transparent) }
            }
            if (tooSmall && forced) {
                val a = forcedFullscreenAlert()
                Alert(w, h, a.title, a.message, listOf(a.confirm to false)) { tooSmall = false }
            }
            // leaving (the system's Back) and a save that failed, here too: both show with the bars
            // below, which fullscreen leaves out, so the editor took strokes while its project was
            // saved and let go of (they were lost), and saves failed for as long as it lasted unsaid
            if (vm.leaving) LeavingBox(vm.leavingShown, s::leavingText)
            SaveTroubleAlert(vm, w, h)
            KeptAsideAlert(vm, w, h)
            return@BoxWithConstraints
        }
        // the bars
        Box(Modifier.offset(0.dp, 0.dp).size(w.dp, z.topBar.dp).background(rgb(t.background2)).blockTouches())
        Box(Modifier.offset(0.dp, z.topBar.dp).size(side.dp, (h - z.topBar - timelineH).dp).background(rgb(t.background2)).blockTouches())
        Box(Modifier.offset((w - side).dp, z.topBar.dp).size(side.dp, (h - z.topBar - timelineH).dp).background(rgb(t.background2)).blockTouches())

        TopBar(s, vm, w, tools, parts.shows(EditorPart.LIQUIFY_BUTTON), parts.shows(EditorPart.EDIT_SHAPE_BUTTON), labels, onLabels = { labels = !labels }, onMenu = { popover = if (popover == Popover.MENU) null else Popover.MENU }, onFullscreen = {
            fullscreen = true
            popover = null
        }, onFillMore = {
            popover = null
            vm.openSettings(toFill = true)
        }, onScalingModes = { x, y ->
            popover = if (popover == Popover.SCALING_MODES) null else Popover.SCALING_MODES
            anchor = Offset(x, y)
        }, onResizingFilters = { x, y ->
            popover = if (popover == Popover.RESIZING_FILTERS) null else Popover.RESIZING_FILTERS
            anchor = Offset(x, y)
        }, onSelectionModes = { x, y ->
            popover = if (popover == Popover.SELECTION_MODES) null else Popover.SELECTION_MODES
            anchor = Offset(x, y)
        }, onSelectionMore = { x, y ->
            popover = if (popover == Popover.SELECTION_MORE) null else Popover.SELECTION_MORE
            anchor = Offset(x, y)
        }, onPathModes = { x, y ->
            popover = if (popover == Popover.PATH_MODES) null else Popover.PATH_MODES
            anchor = Offset(x, y)
        }, onSliderPress = { strength, left, bottom, width ->
            val opened = sliderPreviewPressed(s, strength, left, bottom, width)
            if (opened != null) {
                popover = null
                sliderPreview = opened
            }
        }, onSliderLift = { strength, lift -> sliderPreview = sliderPreviewLifted(sliderPreview, strength, lift) })
        // left-handed, the tool bar goes right and the other bar and the panel left
        val sides = kept(remember(version, w) { editorSides(w, s.appearance().leftHanded) })
        // the keys for the panels, the colour picker and the menu on top
        LaunchedEffect(vm.panelKeys) {
            when (vm.panelShortcut) {
                Shortcut.ColourPicker -> {
                    popover = Popover.COLOUR
                    anchor = Offset(sides.otherX + z.sideBar / 2f, z.topBar + z.button / 2f - otherScroll)
                }
                Shortcut.DrawingLayerList -> layersOpen = !layersOpen
                Shortcut.Properties -> propertiesOpen = !propertiesOpen
                Shortcut.CloseMenu -> popover = null
                else -> {}
            }
        }
        // the tool bar: the bone tools while a rig is selected
        Box(Modifier.offset(sides.toolsX.dp, 0.dp)) {
        val boneBar = remember(version) { if (parts.shows(EditorPart.BONE_BAR)) s.boneBar() else null }
        if (boneBar != null) BoneToolBar(s, vm, boneBar) { popover = null }
        // and the mesh tools while a mesh is
        val meshBar = remember(version) { if (parts.shows(EditorPart.MESH_BAR)) s.meshBar() else null }
        if (meshBar != null) {
            val content = toolBarContent(MESH_BAR_BUTTONS.toUInt())
            val ts = scrollWithin(toolScroll, content, barH)
            Window(0f, z.topBar, z.button, barH, onScroll = { d -> toolScroll = scrollWithin(ts + d, content, barH) }) {
                MeshToolBar(s, vm, meshBar, ts, onBack = { popover = null }) { mode, middle ->
                    // the add button opens its popover (and closes it), another mode closes it
                    val opens = mode == io.github.artcraftandroid.tooncraft.core.MeshMode.ADD && popover != Popover.ADD_MESH
                    popover = if (opens) Popover.ADD_MESH else null
                    if (opens) anchor = Offset(sides.toolsX + z.button / 2f, middle)
                }
            }
        }
        // (the mesh let go of by other means takes its popover with it)
        LaunchedEffect(meshBar == null) { if (meshBar == null && popover == Popover.ADD_MESH) popover = null }
        if (boneBar == null && meshBar == null) {
            // (the list, its icons and its height never change: asked for once)
            val toolList = remember { tools().map { it to toolIcon(it) } }
            val content = remember { toolBarContent(toolList.size.toUInt()) }
            val ts = scrollWithin(toolScroll, content, barH)
            Window(0f, z.topBar, z.button, barH, onScroll = { d -> toolScroll = scrollWithin(ts + d, content, barH) }) {
                toolList.forEachIndexed { i, (tool, icon) ->
                    val ty = z.topBar + i * z.button - ts
                    At(0f, ty, z.button, z.button) {
                        IconButton(icon, on = tool == tools.tool && !tools.resting, modifier = Modifier.fillMaxSize()) {
                            // a second tap on a brush tool opens the brush library, on the path tool Add Shape
                            val again = s.tapTool(tool)
                            if (again && tool == io.github.artcraftandroid.tooncraft.core.Tool.SMUDGE && s.liquifyActive()) {
                                // while it liquifies, Liquify's popover in place of the brush library
                                popover = if (popover == Popover.LIQUIFY) null else Popover.LIQUIFY
                                anchor = Offset(sides.toolsX + z.button / 2f, ty + z.button / 2f)
                            } else if (again && tool.hasBrush()) {
                                if (popover == Popover.BRUSHES) {
                                    popover = null
                                } else {
                                    s.openBrushLibrary()
                                    popover = Popover.BRUSHES
                                    anchor = Offset(sides.toolsX + z.button / 2f, ty + z.button / 2f)
                                }
                            } else if (again && tool == io.github.artcraftandroid.tooncraft.core.Tool.PATH) {
                                popover = if (popover == Popover.ADD_SHAPE) null else Popover.ADD_SHAPE
                                anchor = Offset(sides.toolsX + z.button / 2f, ty + z.button / 2f)
                            } else if (popover == Popover.BRUSHES || popover == Popover.ADD_SHAPE || popover == Popover.LIQUIFY) {
                                popover = null
                            }
                            vm.changed()
                        }
                    }
                }
            }
        }
        }
        Box(Modifier.offset((sides.otherX - (w - z.sideBar)).dp, 0.dp)) {
            val otherContent = remember { otherBarContent() }
            val os = scrollWithin(otherScroll, otherContent, barH)
            Window(w - z.sideBar, z.topBar, z.sideBar, barH, onScroll = { d -> otherScroll = scrollWithin(os + d, otherContent, barH) }) {
                Box(Modifier.offset(0.dp, (-os).dp)) {
                    RightBar(s, vm, w, tools, if (propertiesOpen) propertiesTab == 1 else null, layersOpen, propertiesOpen, onLayers = { layersOpen = !layersOpen }, onProperties = { propertiesOpen = !propertiesOpen }, onColour = {
                        // a second tap closes the picker, floating or not
                        if (s.colourPanelFloating()) {
                            s.closeColourPanel()
                            vm.changed()
                        } else {
                            popover = if (popover == Popover.COLOUR) null else Popover.COLOUR
                            anchor = Offset(sides.otherX + z.sideBar / 2f, z.topBar + z.button / 2f - os)
                        }
                    })
                }
            }
        }
        // both open, they share the column: the layers part as tall as its rows, at most half
        // (left-handed, the panel takes no room for the tool options' tab)
        val options = tools.sliders || tools.tool == io.github.artcraftandroid.tooncraft.core.Tool.FILL
        val panelTop = z.topBar + if (labels && options && !tools.resting && !sides.leftHanded) z.labelsTab else 0f
        val panelShift = sides.panelX - (w - z.sideBar - z.panelWidth)
        val panelBottom = h - timelineH
        // the canvas moves to the middle of the room beside the docked panel (while it fits there)
        val panelColumn = if ((layersOpen || propertiesOpen) && !full) z.panelWidth * density else 0f
        SideEffect {
            val before = s.viewMap()
            if (sides.leftHanded) s.setPanelColumn(panelColumn, 0f) else s.setPanelColumn(0f, panelColumn)
            if (s.viewMap() != before) vm.changed()
        }
        val split = if (layersOpen && propertiesOpen) {
            val rows = remember(vm.version) { s.drawingLayers().size }
            panelTop + minOf(z.panelRow * rows + z.panelHeader, (panelBottom - panelTop) / 2f)
        } else {
            panelBottom
        }
        Box(Modifier.offset(panelShift.dp, 0.dp)) {
            if (layersOpen) LayersPanel(s, vm, w, h, panelTop, split)
            if (propertiesOpen) {
                PropertiesPanel(s, vm, w, if (layersOpen) split else panelTop, panelBottom, propertiesTab, onTab = { propertiesTab = it }, onEffectMenu = { row, header, x, y ->
                    effectMenu = row to header
                    popover = Popover.EFFECT_MENU
                    anchor = Offset(x + panelShift, y)
                }) { x, y ->
                    popover = Popover.COLOUR
                    anchor = Offset(x + panelShift, y)
                }
            }
        }
        Timeline(s, vm, w, h - timelineH, timelineH, tl, sides.leftHanded, renamingRow, onRenamed = { renamingRow = null }, onFps = { popover = if (popover == Popover.FPS) null else Popover.FPS }, onSettings = { which, x, y ->
            popover = which
            anchor = Offset(x, y)
        }, onRowMenu = { row, x, y ->
            menuRow = row
            popover = Popover.ROW_MENU
            anchor = Offset(x, y)
        }, onKeyRowMenu = { x, y ->
            popover = Popover.KEY_ROW_MENU
            anchor = Offset(x, y)
        }, onCellMenu = { row, x, y ->
            menuRow = row
            popover = Popover.CELL_MENU
            anchor = Offset(x, y)
        }, hierarchyOpen = popover == Popover.HIERARCHY, curvesOpen = popover == Popover.EASING, onHierarchy = {
            popover = if (popover == Popover.HIERARCHY) null else Popover.HIERARCHY
        }, onHierarchyButton = { hierarchyButton = it }, onCursorMenu = { x, y ->
            popover = Popover.CURSOR_MENU
            anchor = Offset(x, y)
        }, onMarkerInfo = { i, x, y ->
            markerIndex = i
            markerAnchor = Offset(x, y)
            pendingInfo = null
            popover = Popover.MARKER_INFO
        }, pendingInfo = pendingInfo, onInfoAnchor = { x, y ->
            markerAnchor = Offset(x, y)
            pendingInfo = null
        })
        // the hierarchy popover points at a button the folded timeline no longer shows
        LaunchedEffect(tl.expanded) { if (!tl.expanded && popover == Popover.HIERARCHY) popover = null }

        // the breadcrumb while a symbol is open
        val crumb = remember(version) { if (parts.shows(EditorPart.CRUMB)) s.symbolPath() else null }
        if (crumb != null && !full) Crumb(s, vm, crumb)
        // the backup reminder's card, above the breadcrumb, under the panels and popovers
        BackupReminder(s, vm, w, h, shown = !full)
        if (helpOpen) {
            HelpCard(w, h, onClose = { helpOpen = false }, onShareLog = {
                helpOpen = false
                io.github.artcraftandroid.tooncraft.LogShare.share(context) { vm.logTrouble = it }
            }, onPage = { row, ask ->
                helpOpen = false
                vm.openHelp(row, ask)
            })
        }
        HelpPages(vm, w, h)
        // leaving waits on the project's save: no input meanwhile, and (a slow save) a notice saying so
        if (vm.leaving) LeavingBox(vm.leavingShown, s::leavingText)
        // a save that failed, told once; a leave's offers to leave without saving
        SaveTroubleAlert(vm, w, h)
        KeptAsideAlert(vm, w, h)
        // no GPU device for the canvas, either way, told once
        vm.canvasTrouble?.let { t -> Alert(w, h, t.title, t.message, listOf("OK" to false)) { vm.canvasTrouble = null } }
        // Share Log (the Help card's) couldn't make the log ready
        vm.logTrouble?.let { m -> Alert(w, h, "Share Log", m, listOf("OK" to false)) { vm.logTrouble = null } }
        // the quick guide, the first time the editor comes on (and its others when due)
        LaunchedEffect(Unit) {
            s.editorShown()
            vm.changed()
        }
        QuickGuideCard(s, vm, w, h)
        // a plugin's panel or a filter's, and safe mode's question after a start that followed a crash
        PluginPanelView(vm, w, h)
        DrawnPanelView(vm, w, h)
        WebPanelView(vm, w, h)
        SafeModeAsk(vm, w, h)

        // a notice from the core (taken by the view model at each change), shown for a moment
        vm.canvasNotice?.let { (n, count) -> NoticeBox(n, count) { vm.canvasNotice = null } }

        // the colour picker: a popover, or (dragged off its button) floating as a panel, kept the
        // same through the change so a drag carries on
        if (colourShown) ColourPopover(s, vm, w, h, anchor.x, anchor.y) { if (popover == Popover.COLOUR) popover = null }
        when (popover) {
            Popover.MENU -> MenuPopover(s.guideMenu(), w, pluginMenuRows(vm), onPick = { item ->
                when (item) {
                    "Projects" -> vm.toProjects()
                    "Library" -> vm.openLibrary()
                    "Settings" -> vm.openSettings(toFill = false)
                    "Export" -> vm.openExport()
                    "Help" -> helpOpen = true
                    "Flip Canvas X" -> s.flipCanvas(true)
                    "Flip Canvas Y" -> s.flipCanvas(false)
                    "Enable Guides" -> s.toggleGuides()
                    "Enable Ruler" -> s.toggleRuler()
                    "Edit Guides" -> {
                        s.editGuides()
                        propertiesOpen = true
                    }
                }
                vm.changed()
                popover = null
            }) { popover = null }
            Popover.FPS -> FpsPopover(s, vm, w, h, tl) { popover = null }
            Popover.EASING -> EasingPopover(s, vm, w, anchor.x, anchor.y) { popover = null }
            Popover.ONION -> OnionPopover(s, vm, w, h, anchor.x, anchor.y) { popover = null }
            Popover.LOOP -> LoopPopover(s, vm, w, h, anchor.x, anchor.y) { popover = null }
            Popover.COLOUR -> {}
            Popover.ADD_ROW_MENU -> {
                val groups = s.rowAddMenu().map { g -> g.map { it to rowAddLabel(it) } }
                MenuAbove(w, anchor.x, anchor.y, 230f, groups, onClose = { popover = null }, screenH = h) { item ->
                    popover = null
                    // Audio asks how: the Add Audio alert
                    when (item) {
                        io.github.artcraftandroid.tooncraft.core.RowAddItem.AUDIO -> addAudio = true
                        io.github.artcraftandroid.tooncraft.core.RowAddItem.VIDEO,
                        io.github.artcraftandroid.tooncraft.core.RowAddItem.IMAGE,
                        io.github.artcraftandroid.tooncraft.core.RowAddItem.IMAGE_SEQUENCE,
                        -> addMedia = item
                        else -> s.rowAdd(item)
                    }
                    vm.changed()
                }
            }
            Popover.ROW_MENU -> {
                val row = tl.rows.firstOrNull { it.index.toInt() == menuRow }
                val groups: List<List<Pair<Any, String>>> = s.rowMenu(menuRow.toUInt()).map { g -> g.map { it as Any to rowActionLabel(it) } } + pluginGroup(vm, io.github.artcraftandroid.tooncraft.core.PluginPlace.ROW)
                // right of the row's header (the anchor is its top middle)
                val z = Look.sizes
                val header = Bounds(anchor.x - z.layerColumn / 2f, anchor.y, z.layerColumn, z.timelineRow)
                TimelineMenu(TimelineMenuKind.ROW, header, w, h, 230f, groups, onClose = { popover = null }, icon = { if (it is RowAction) rowActionIcon(it) else Icon.SETTINGS_PLUGINS }) { action ->
                    popover = null
                    if (action is io.github.artcraftandroid.tooncraft.core.PluginAction) {
                        vm.plugins.runAction(action.key)
                        vm.pluginsChanged()
                    } else if (action == RowAction.RENAME) {
                        // a row's name, or the paper's at its place after the last row
                        val name = row?.name ?: tl.paperName.takeIf { menuRow == tl.paperIndex.toInt() }
                        if (name != null) renamingRow = menuRow to name
                    } else if (action is RowAction) {
                        s.rowAction(menuRow.toUInt(), action)
                        vm.changed()
                    }
                }
            }
            Popover.KEY_ROW_MENU -> {
                val groups = s.keyRowMenu().map { g -> g.map { it to keyRowActionLabel(it) } }
                if (groups.isEmpty()) {
                    popover = null
                } else {
                    MenuAbove(w, anchor.x, anchor.y, 250f, groups, onClose = { popover = null }, screenH = h) { action ->
                        popover = null
                        s.keyRowAction(action)
                        vm.changed()
                    }
                }
            }
            Popover.KEY_MENU -> {
                // a selected key tapped again, or a selected row's empty frame
                val groups = s.keyMenu().map { g -> g.map { it to keyMenuActionLabel(it) } }
                if (groups.isEmpty()) {
                    popover = null
                } else {
                    MenuAbove(w, anchor.x, anchor.y, 230f, groups, onClose = { popover = null }, screenH = h) { action ->
                        popover = null
                        s.keyMenuAction(action)
                        vm.changed()
                    }
                }
            }
            Popover.DRAWING_MENU -> {
                val groups: List<List<Pair<Any, String>>> = s.drawingMenu().map { g -> g.map { it as Any to drawingActionLabel(it) } } + pluginGroup(vm, io.github.artcraftandroid.tooncraft.core.PluginPlace.DRAWING)
                MenuAbove(w, anchor.x, anchor.y, 230f, groups, onClose = { popover = null }, screenH = h) { action ->
                    popover = null
                    if (action is io.github.artcraftandroid.tooncraft.core.PluginAction) {
                        vm.plugins.runAction(action.key)
                        vm.pluginsChanged()
                    } else if (action is io.github.artcraftandroid.tooncraft.core.DrawingAction) {
                        s.drawingAction(action)
                        vm.changed()
                    }
                }
            }
            Popover.SCENES -> ScenesPopover(s, vm, w, h) { popover = null }
            Popover.HIERARCHY -> HierarchyPopover(s, vm, w, h, hierarchyButton.x, hierarchyButton.y) { popover = null }
            Popover.CELL_MENU -> {
                // a transform row's cell menu: its one item opens the popover
                val words = remember(vm.version, menuRow) { s.rowCellMenu(menuRow.toUInt()) }
                if (words == null) {
                    popover = null
                } else {
                    MenuAbove(w, anchor.x, anchor.y, hierarchySizes().cellMenuWidth, listOf(listOf(Unit to words)), onClose = { popover = null }, screenH = h) {
                        popover = Popover.HIERARCHY
                    }
                }
            }
            Popover.TIMELINE_HEIGHT -> MenuAbove(
                w, anchor.x, anchor.y, 300f, listOf(listOf(Unit to resetTimelineHeightLabel())), onClose = { popover = null },
                pad = Look.sizes.actionMenuPad, labelX = Look.sizes.actionLabelX,
            ) {
                popover = null
                s.resetTimelineHeight()
                vm.changed()
            }
            Popover.CURSOR_MENU -> CursorMenuPopover(s, vm, w, anchor.x, anchor.y, onInfo = { i, first ->
                markerIndex = i
                pendingInfo = i to first
                popover = Popover.MARKER_INFO
            }) { popover = null }
            Popover.MARKER_INFO -> {
                val i = markerIndex
                // shown once its marker is laid out (Set Marker's waits a frame)
                if (i == null) {
                    popover = null
                } else if (pendingInfo == null) {
                    MarkerInfoPopover(s, vm, w, markerAnchor.x, markerAnchor.y, i, onColour = { x, y ->
                        if (s.editMarkerColour(i)) {
                            markerBack = i
                            popover = Popover.COLOUR
                            anchor = Offset(x, y)
                            vm.changed()
                        }
                    }) { popover = null }
                }
            }
            Popover.EFFECT_MENU -> {
                val m = effectMenu
                if (m == null) popover = null else EffectMenuPopover(s, vm, h, m.first, m.second, anchor.x, anchor.y) { popover = null }
            }
            Popover.BRUSHES -> BrushLibraryPopover(s, vm, w, h, anchor.y) { popover = null }
            Popover.LIQUIFY -> LiquifyPopover(s, vm, w, h, anchor.y) { popover = null }
            Popover.ADD_MESH -> AddMeshPopover(s, vm, w, h, anchor.y) { popover = null }
            Popover.SCALING_MODES -> ScalingModeList(s, vm, w, anchor.x, anchor.y) { popover = null }
            Popover.RESIZING_FILTERS -> ResizingFilterList(s, vm, w, anchor.x, anchor.y) { popover = null }
            Popover.SELECTION_MODES -> SelectionModeList(s, vm, w, anchor.x, anchor.y) { popover = null }
            Popover.SELECTION_MORE -> SelectionMoreMenu(s, vm, w, anchor.x, anchor.y, onSoftEdge = { popover = Popover.SOFT_EDGE }) { popover = null }
            Popover.SOFT_EDGE -> SoftEdgePopover(s, vm, w) { popover = null }
            Popover.ADD_SHAPE -> AddShapePopover(s, vm, w, h, anchor.y) { popover = null }
            Popover.PATH_MODES -> PathModeList(s, vm, w, anchor.x, anchor.y) { popover = null }
            null -> {
                if (parts.shows(EditorPart.TRANSFORM_MENU)) TransformMenuPopover(s, vm, w)
                if (parts.shows(EditorPart.TEXT_GIZMO)) TextMenuPopover(s, vm, w)
            }
        }
        sliderPreview?.let { at -> SliderPreviewPopover(s, vm, w, at) { sliderPreview = null } }
        // Perspective or Warp picked on a layer without a selection: edit its whole content?
        val scalingAsk = remember(version) { if (parts.shows(EditorPart.SCALING_PROMPT)) s.scalingPrompt() else null }
        if (scalingAsk != null) {
            Alert(w, h, scalingAsk.title, scalingAsk.message, listOf("Cancel" to false, scalingAsk.confirm to true)) { choice ->
                s.answerScalingPrompt(choice == 1)
                vm.changed()
            }
        }
        // sound: the Add Audio alert, the recording sheet
        SoundLayer(s, vm, version, w, h, addAudio) { addAudio = false }
        MediaLayer(s, vm, w, h, addMedia) { addMedia = null }
        // Warp mode picked on a layer without a selection or a Warp effect: add one?
        val warpAsk = remember(version) { if (parts.shows(EditorPart.WARP_PROMPT)) s.warpPrompt() else null }
        if (warpAsk != null) {
            val buttons = mutableListOf("Cancel" to false, "Add Effect" to true)
            if (warpAsk.editContents) buttons.add("Edit Layer Contents" to true)
            Alert(w, h, warpAsk.title, warpAsk.message, buttons) { choice ->
                s.answerWarpPrompt(
                    when (choice) {
                        1 -> io.github.artcraftandroid.tooncraft.core.WarpAnswer.ADD_EFFECT
                        2 -> io.github.artcraftandroid.tooncraft.core.WarpAnswer.EDIT_LAYER_CONTENTS
                        else -> io.github.artcraftandroid.tooncraft.core.WarpAnswer.CANCEL
                    },
                )
                vm.changed()
            }
        }
        // Generate Mesh over a mesh with keyframes or bones bound to it: replace it?
        val meshAsk = remember(version) { s.meshPrompt() }
        if (meshAsk != null) {
            Alert(w, h, meshAsk.title, meshAsk.message, listOf("Cancel" to false, meshAsk.confirm to true)) { choice ->
                s.answerMeshPrompt(choice == 1)
                vm.changed()
            }
        }
        // a property row's Migrate Legacy Keyframes: go ahead?
        val migrateAsk = remember(version) { if (parts.shows(EditorPart.MIGRATE_PROMPT)) s.migratePrompt() else null }
        if (migrateAsk != null) {
            Alert(w, h, migrateAsk.title, migrateAsk.message, listOf("Cancel" to false, migrateAsk.confirm to false)) { choice ->
                s.answerMigratePrompt(choice == 1)
                vm.changed()
            }
        }
        // the curves button with no keyframe to show
        val curvesAlert = remember(version) { if (parts.shows(EditorPart.CURVES_ALERT)) s.curvesAlert() else null }
        if (curvesAlert != null) {
            Alert(w, h, curvesAlert, "", listOf("OK" to false)) {
                s.dismissCurvesAlert()
                vm.changed()
            }
        }
        // a drag refused by a locked group: unlock it?
        val lockedAsk = remember(version) { if (parts.shows(EditorPart.LOCKED_GROUP_PROMPT)) s.lockedGroupPrompt() else null }
        if (lockedAsk != null) {
            Alert(w, h, lockedAsk.title, lockedAsk.message, listOf("Cancel" to false, lockedAsk.confirm to true)) { choice ->
                s.answerLockedGroupPrompt(choice == 1)
                vm.changed()
            }
        }
        val settingsTab = vm.settingsTab
        if (settingsTab != null) SettingsSheet(s, vm, w, h, settingsTab, vm.settingsToFill) { vm.settingsTab = null }
        // the Library sheet over the editor while it is open (its pickers kept while it isn't: files picked as
        // the screen was made again come in all the same)
        val libraryPicker = rememberSystemLibraryPicker { files -> takeLibraryFiles(s, vm, files) }
        if (vm.clipLibrary) ClipLibrarySheet(s, vm, w, h, libraryPicker) { vm.closeLibrary() }
        // the brush editor over everything while it is open
        val brushEditor = remember(version) { if (parts.shows(EditorPart.BRUSH_EDITOR)) s.brushEditor() else null }
        if (brushEditor != null) BrushEditorScreen(s, vm, brushEditor, w, h)
        // the Export page over everything while it is open
        if (vm.exporting) ExportScreen(s, vm, w, h) {
            vm.exporting = false
            vm.changed()
        }
        // an import's progress sheet over all of it
        ImportLayer(s, vm, w, h) { vm.closeLibrary() }
    }
}

/** Whether these parts (the core's `partsShown`) hold [part]: its bit is its place in the list. */
internal fun ULong.shows(part: EditorPart): Boolean = (this shr part.ordinal) and 1uL != 0uL

/**
 * What shows over the canvas, under the bars: the camera's outline and its darkened outside, the guides and the ruler,
 * the tools' boxes, points and handles, the flashes and labels. Looked at again whenever the session changes or a
 * pointer moves on the canvas: one question for them all, each then asking for itself only while it shows.
 */
@Composable
private fun CanvasOverlays(s: Session, vm: CanvasViewModel, canvasTop: Float, canvasLeft: Float, canvasW: Float) {
    val parts = remember(vm.version, vm.moves) { s.partsShown() }
    if (parts.shows(EditorPart.CAMERA)) CameraOverlayView(s, vm)
    // the drawing guide, the ruler and their handles
    if (parts.shows(EditorPart.GUIDES)) GuideOverlayView(s, vm)
    if (parts.shows(EditorPart.TRANSFORM_GIZMO)) TransformGizmoOverlay(s, vm, canvasTop, canvasLeft, canvasW)
    // the outline of the area the selection tool is drawing
    if (parts.shows(EditorPart.SELECTION_OUTLINE)) SelectionOutlineOverlay(s, vm)
    if (parts.shows(EditorPart.FILL_FLASH)) FillFlashOverlay(s, vm)
    // the way of the eraser's trim
    if (parts.shows(EditorPart.TRIM_LINE)) TrimLineOverlay(s, vm)
    // the path tool's points over the selected path layer
    if (parts.shows(EditorPart.PATH_GIZMO)) PathGizmoOverlay(s, vm)
    // the bone tool's bones over the rig's layer
    if (parts.shows(EditorPart.BONE_GIZMO)) BoneGizmoOverlay(s, vm)
    // the mesh tool's mesh over its layer
    if (parts.shows(EditorPart.MESH_GIZMO)) MeshGizmoOverlay(s, vm)
    if (parts.shows(EditorPart.SHAPE_HANDLES)) ShapeHandlesOverlay(s, vm)
    if (parts.shows(EditorPart.CROP_GIZMO)) CropGizmoOverlay(s, vm)
    // the text tool's box over the text being edited
    if (parts.shows(EditorPart.TEXT_GIZMO)) TextGizmoOverlay(s, vm)
    // the pipette's loupe while the pipette is in hand
    if (parts.shows(EditorPart.PIPETTE_LOUPE)) PipetteLoupeOverlay(s, vm)
    // the page flip's number wheel while three fingers flip through the frames
    if (parts.shows(EditorPart.PAGE_FLIP_WHEEL)) PageFlipWheelOverlay(s, vm)
    // the name of a tool just picked from the bar
    if (parts.shows(EditorPart.TOOL_BANNER)) ToolBannerOverlay(s, vm)
}

@Composable
private fun TopBar(
    s: Session,
    vm: CanvasViewModel,
    w: Float,
    tools: ToolState,
    liquifyButton: Boolean,
    editShapeButton: Boolean,
    labels: Boolean,
    onLabels: () -> Unit,
    onMenu: () -> Unit,
    onFullscreen: () -> Unit,
    onFillMore: () -> Unit,
    onScalingModes: (Float, Float) -> Unit,
    onResizingFilters: (Float, Float) -> Unit,
    onSelectionModes: (Float, Float) -> Unit,
    onSelectionMore: (Float, Float) -> Unit,
    onPathModes: (Float, Float) -> Unit,
    onSliderPress: (Boolean, Float, Float, Float) -> Unit,
    onSliderLift: (Boolean, BarSliderLift) -> Unit,
) {
    val t = Look.theme
    val z = Look.sizes
    if (w > z.wideScreen) {
        // wide: the menu's first items as words, where the core puts them
        for (word in remember { wideBarWords() }) {
            val text = word.label
            At(word.x, 0f, word.width, z.topBar) {
                Box(Modifier.fillMaxSize().clickable {
                    when (text) {
                        "Actions" -> onMenu()
                        "Projects" -> vm.toProjects()
                        "Library" -> vm.openLibrary()
                    }
                }, contentAlignment = Alignment.Center) {
                    Label(text, 16f, rgb(t.icon))
                }
            }
        }
    } else {
        At(0f, 0f, z.button, z.button) { IconButton(Icon.BURGER, modifier = Modifier.fillMaxSize(), onClick = onMenu) }
    }
    At(w - z.fullscreen - z.fullscreenInset, z.fullscreenInset, z.fullscreen, z.fullscreen) {
        Canvas(Modifier.fillMaxSize().clickable(onClick = onFullscreen)) { drawIcon(Icon.FULLSCREEN, rgb(t.foreground).copy(alpha = 0.2f)) }
    }
    // no tool in hand (put down for an effect): no options
    if (tools.resting) return
    if (tools.tool == io.github.artcraftandroid.tooncraft.core.Tool.POINTER) {
        TransformOptions(s, vm, w, onScalingModes, onResizingFilters)
        return
    }
    if (tools.tool == io.github.artcraftandroid.tooncraft.core.Tool.SELECTION) {
        SelectionOptions(s, vm, w, onSelectionModes, onSelectionMore)
        return
    }
    if (tools.tool == io.github.artcraftandroid.tooncraft.core.Tool.PATH) {
        PathOptions(s, vm, w, onPathModes)
        return
    }
    val fill = tools.tool == io.github.artcraftandroid.tooncraft.core.Tool.FILL
    // the brush tools' sliders (and the mesh tool's while it smudges), the fill tool's Threshold and More
    if (!tools.sliders && !fill) return
    // narrow or wide (a screen wider than the reference's portrait): the core's sizes and gaps
    val bl = remember(w) { barLooks(w) }
    val sw = bl.sliderWidth
    val strengthRight = w - z.fullscreen - z.fullscreenInset - 23f
    // the fill tool's More sits where the strength slider ends, its Threshold slider before it
    val moreW = bl.moreWidth
    val strengthLeft = if (fill) strengthRight - moreW else strengthRight - sw
    val sizeLeft = if (fill) strengthLeft - bl.moreGap - sw else strengthLeft - bl.sliderGap - sw
    val names = if (fill) listOf("Threshold", "More") else listOf("Size", "Strength")
    val secondW = if (fill) moreW else sw
    val drop = if (labels) z.labelsSliderDrop else 0f
    // the smudge tool's Liquify button before the sliders, on a pixel layer
    val liquifyShown = tools.tool == io.github.artcraftandroid.tooncraft.core.Tool.SMUDGE && liquifyButton
    // the brush's or eraser's Edit Shape button there, after a stroke Shape Assist made a shape of
    val editShapeShown = editShapeButton &&
        (tools.tool == io.github.artcraftandroid.tooncraft.core.Tool.BRUSH || tools.tool == io.github.artcraftandroid.tooncraft.core.Tool.ERASER)
    val firstLeft = if (liquifyShown || editShapeShown) liquifyOptionLeft(w, w) else sizeLeft
    if (labels) {
        val tabLeft = firstLeft - bl.tabBefore
        Canvas(Modifier.offset((tabLeft - 10f).dp, 0.dp).size((w - z.sideBar - tabLeft + 10f).dp, (z.topBar + z.labelsTab).dp).blockTouches()) {
            val u = density
            val fill = rgb(t.background2)
            drawRoundRect(fill, topLeft = Offset(10f * u, 0f), size = Size(size.width - 10f * u, size.height), cornerRadius = CornerRadius(18f * u))
            drawRect(fill, topLeft = Offset(10f * u, 0f), size = Size(size.width - 10f * u, size.height / 2))
            drawRect(fill, topLeft = Offset(size.width / 2, 0f), size = Size(size.width / 2, size.height))
            // the concave corner joining the bar
            val r = 10f * u
            val top = z.topBar * u
            drawPath(
                Path().apply {
                    moveTo(0f, top)
                    lineTo(r, top)
                    lineTo(r, top + r)
                    arcTo(androidx.compose.ui.geometry.Rect(Offset(-r, top), Size(2 * r, 2 * r)), 0f, -90f, false)
                    close()
                },
                fill,
            )
        }
        At(sizeLeft, z.labelsTextY - 12f, sw, 24f) { Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Label(names[0], bl.labelSize, rgb(t.foreground), semibold = bl.labelSemibold) } }
        At(strengthLeft, z.labelsTextY - 12f, secondW, 24f) { Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Label(names[1], bl.labelSize, rgb(t.foreground), semibold = bl.labelSemibold) } }
    }
    if (fill) {
        At(sizeLeft, drop, sw, z.topBar) {
            BarSlider(tools.threshold, Modifier.fillMaxSize()) {
                s.setFillThreshold(it)
                vm.changed()
            }
        }
        At(strengthLeft, drop, moreW, z.topBar) {
            Canvas(Modifier.fillMaxSize().clickable(onClick = onFillMore)) { drawIcon(Icon.MORE, rgb(t.foreground)) }
        }
    } else {
        // each opens its preview while held (kept after a tap on the knob)
        At(sizeLeft, drop, sw, z.topBar) {
            BarSlider(
                tools.size,
                Modifier.fillMaxSize(),
                onPress = { onSliderPress(false, sizeLeft, drop + z.topBar, sw) },
                onLift = { onSliderLift(false, it) },
            ) {
                s.setBrushSize(it)
                vm.changed()
            }
        }
        At(strengthLeft, drop, sw, z.topBar) {
            BarSlider(
                tools.strength,
                Modifier.fillMaxSize(),
                onPress = { onSliderPress(true, strengthLeft, drop + z.topBar, sw) },
                onLift = { onSliderLift(true, it) },
            ) {
                s.setBrushStrength(it)
                vm.changed()
            }
        }
        if (liquifyShown) LiquifyButton(s, vm, w, drop, labels) {}
        if (editShapeShown) EditShapeButton(s, vm, w, drop)
    }
    At(firstLeft - bl.arrowBefore - 12.5f, (z.topBar - 38f) / 2f, 25f, 38f) {
        Canvas(Modifier.fillMaxSize().clickable(onClick = onLabels)) {
            val c = center
            val u = density
            val p = if (labels) {
                Path().apply {
                    moveTo(c.x - 5.5f * u, c.y - 2.5f * u)
                    lineTo(c.x + 5.5f * u, c.y - 2.5f * u)
                    lineTo(c.x, c.y + 5f * u)
                    close()
                }
            } else {
                Path().apply {
                    moveTo(c.x - 5f * u, c.y - 5.5f * u)
                    lineTo(c.x + 5f * u, c.y)
                    lineTo(c.x - 5f * u, c.y + 5.5f * u)
                    close()
                }
            }
            drawPath(p, rgb(t.icon))
        }
    }
}

private fun io.github.artcraftandroid.tooncraft.core.Tool.hasBrush(): Boolean = when (this) {
    io.github.artcraftandroid.tooncraft.core.Tool.BRUSH,
    io.github.artcraftandroid.tooncraft.core.Tool.ERASER,
    io.github.artcraftandroid.tooncraft.core.Tool.SMUDGE,
    -> true
    else -> false
}

/**
 * The top bar's slider: a 4-unit track filled left of a 30-unit thumb. A press on the knob holds it
 * where taken, elsewhere it jumps there; up or down from the track it moves finer; let go, the
 * lift's last moment is dropped (the core's grip). [onPress] and [onLift] say when it is taken and
 * how it was let go.
 */
@Composable
fun BarSlider(value: Float, modifier: Modifier, onPress: () -> Unit = {}, onLift: (BarSliderLift) -> Unit = {}, onChange: (Float) -> Unit) {
    val t = Look.theme
    val z = Look.sizes
    val change by rememberUpdatedState(onChange)
    val pressed by rememberUpdatedState(onPress)
    val lifted by rememberUpdatedState(onLift)
    val now by rememberUpdatedState(value)
    val growth by rememberUpdatedState(LocalTouchGrowth.current)
    Canvas(
        modifier.pointerInput(Unit) {
            awaitEachGesture {
                val down = awaitFirstDown()
                val pen = down.type == PointerType.Stylus
                val u = density
                val width = size.width / u
                val middle = size.height / u / 2f
                var grip = barSliderGrip(width, now, down.position.x / u, down.position.y / u - middle, nowSeconds(), growth)
                down.consume()
                change(grip.t)
                pressed()
                val released = drag(down.id) {
                    grip = barSliderFollow(grip, width, it.position.x / u, it.position.y / u - middle, nowSeconds())
                    change(grip.t)
                    it.consume()
                }
                if (released) {
                    val lift = barSliderLift(grip, nowSeconds(), pen)
                    if (lift.value != grip.t) change(lift.value)
                    lifted(lift)
                } else {
                    lifted(BarSliderLift(grip.t, false))
                }
            }
        },
    ) {
        val u = density
        val half = z.sliderThumb / 2f * u
        val y = size.height / 2
        val track = z.sliderTrack * u
        val x = barSliderKnobX(size.width / u, value.coerceIn(0f, 1f)) * u
        drawRoundRect(rgb(t.sliderTrack), topLeft = Offset(0f, y - track / 2), size = Size(size.width, track), cornerRadius = CornerRadius(track / 2))
        drawRoundRect(rgb(t.sliderFill), topLeft = Offset(0f, y - track / 2), size = Size(x, track), cornerRadius = CornerRadius(track / 2))
        drawCircle(Color.Black.copy(alpha = 0.16f), radius = half, center = Offset(x, y + u))
        drawCircle(rgb(t.sliderFill), radius = half, center = Offset(x, y))
    }
}

@Composable
private fun RightBar(
    s: Session,
    vm: CanvasViewModel,
    w: Float,
    tools: ToolState,
    properties: Boolean?,
    layersOpen: Boolean,
    propertiesOpen: Boolean,
    onLayers: () -> Unit,
    onProperties: () -> Unit,
    onColour: () -> Unit,
) {
    val t = Look.theme
    val z = Look.sizes
    val x = w - z.sideBar
    At(x, z.topBar, z.button, z.button) {
        // a path layer's gradient: its colours evenly spaced across the disc
        val stops = remember(vm.version) { s.wellGradient(true) }
        Canvas(Modifier.fillMaxSize().clickable(onClick = onColour)) {
            if (stops.isEmpty()) drawCircle(rgb(tools.colour), radius = 15f * density) else gradientWell(stops, 15f * density)
            drawCircle(Color(0xFF707070), radius = 15f * density, style = androidx.compose.ui.graphics.drawscope.Stroke(width = density))
        }
    }
    At(x, z.topBar + z.button, z.button, z.button) { IconButton(Icon.LAYERS, on = layersOpen, modifier = Modifier.fillMaxSize(), onClick = onLayers) }
    At(x, z.topBar + 2 * z.button, z.button, z.button) { IconButton(Icon.PROPERTIES, on = propertiesOpen, modifier = Modifier.fillMaxSize(), onClick = onProperties) }
    // the trash: the effect selected in the open Properties panel, else the drawing
    val trashShown = remember(vm.version, properties) { s.trashShown(properties) }
    if (trashShown) {
        At(x, z.topBar + 3 * z.button, z.button, z.button) {
            IconButton(Icon.TRASH, modifier = Modifier.fillMaxSize()) {
                s.trash(properties)
                vm.changed()
            }
        }
    }
    // with a selection, the button letting it go, below the trash
    val selected = remember(vm.version) { s.hasSelection() }
    if (selected) {
        At(x, z.topBar + (if (trashShown) 4 else 3) * z.button, z.button, z.button) {
            IconButton(Icon.CLEAR_SELECTION, modifier = Modifier.fillMaxSize()) {
                s.clearSelection()
                vm.changed()
            }
        }
    }
    At(x, z.topBar + z.undoY, z.button, z.button) {
        IconButton(Icon.UNDO, enabled = tools.canUndo, modifier = Modifier.fillMaxSize()) {
            s.undo()
            vm.changed()
        }
    }
    At(x, z.topBar + z.redoY, z.button, z.button) {
        IconButton(Icon.REDO, enabled = tools.canRedo, modifier = Modifier.fillMaxSize()) {
            s.redo()
            vm.changed()
        }
    }
}

/** A popover's card: the panel colour, a thin edge, corners 14. */
fun Modifier.popoverCard(): Modifier =
    background(rgb(Look.theme.background3), RoundedCornerShape(14.dp)).border(1.dp, rgb(Look.theme.popoverBorder), RoundedCornerShape(14.dp))

/**
 * A popover's arrow beside its card: its tip at ([tipX], [tipY]), [depth] deep, its base [half] each way on the card's
 * side; pointing left (the card right of its source) or right ([pointsRight]: the card left of it).
 */
@Composable
fun SideArrow(tipX: Float, tipY: Float, depth: Float, half: Float, pointsRight: Boolean) {
    val t = Look.theme
    val across = depth + 1.5f
    At(if (pointsRight) tipX - across else tipX, tipY - half, across, 2 * half) {
        Canvas(Modifier.fillMaxSize()) {
            val (base, tip) = if (pointsRight) 0f to size.width else size.width to 0f
            val p = Path().apply {
                moveTo(base, 0f)
                lineTo(tip, size.height / 2)
                lineTo(base, size.height)
                close()
            }
            drawPath(p, rgb(t.background3))
            val edge = if (pointsRight) base + density else base - density
            drawLine(rgb(t.popoverBorder), Offset(edge, 0f), Offset(tip, size.height / 2), density)
            drawLine(rgb(t.popoverBorder), Offset(tip, size.height / 2), Offset(edge, size.height), density)
        }
    }
}

/** Taps outside a popover close it; taps on it stay with it. */
@Composable
fun Scrim(onClose: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Box(Modifier.fillMaxSize().clickable(interactionSource = source, indication = null, onClick = onClose))
}

/**
 * The editor's menu (the core's rows and card), hung by its arrow under the burger, or on a wide
 * screen ([w] across) under Actions, without Projects and Library: each row's icon and label.
 */
@Composable
private fun MenuPopover(words: GuideMenu, w: Float, plugins: List<Pair<String, () -> Unit>>, onPick: (String) -> Unit, onClose: () -> Unit) {
    val t = Look.theme
    val z = Look.sizes
    Scrim(onClose)
    val wide = w > z.wideScreen
    val tipX = if (wide) wideBarWords().last().let { it.x + it.width / 2f } else z.button / 2f
    val tip = Offset(tipX, z.topBar)
    // the plugins' rows after the app's own, a group of their own
    val own = editorMenu(wide).size
    val rows = io.github.artcraftandroid.tooncraft.core.editorMenuWith(wide, plugins.map { it.first })
    val card = io.github.artcraftandroid.tooncraft.core.editorMenuCardWith(tip.x, tip.y, w, wide, plugins.size.toUInt())
    // the guides' and the ruler's rows say what a tap does now (the core's words)
    val shown = { item: String -> if (item == "Enable Guides") words.guides else if (item == "Enable Ruler") words.ruler else item }
    Box(Modifier.offset(card.x.dp, card.y.dp).size(card.width.dp, card.height.dp).popoverCard().blockTouches())
    val half = z.editorMenuArrowHalf
    At(tip.x - half, tip.y, 2 * half, card.y - tip.y + 1f) {
        Canvas(Modifier.fillMaxSize()) {
            val u = density
            val left = Offset(0f, size.height - 0.5f * u)
            val right = Offset(2 * half * u, size.height - 0.5f * u)
            val top = Offset(half * u, 0f)
            val path = Path().apply {
                moveTo(left.x, left.y)
                lineTo(top.x, top.y)
                lineTo(right.x, right.y)
                close()
            }
            drawPath(path, rgb(t.background3))
            drawLine(rgb(t.popoverBorder), left, top, u)
            drawLine(rgb(t.popoverBorder), top, right, u)
        }
    }
    var y = card.y + z.menuPad
    rows.forEachIndexed { i, row ->
        if (i > 0 && rows[i - 1].group != row.group) {
            Box(Modifier.offset(card.x.dp, (y + z.menuGap).dp).size(card.width.dp, 1.dp).background(rgb(t.separator)))
            y += 2 * z.menuGap + 1f
        }
        val top = y
        Box(
            Modifier.offset(card.x.dp, top.dp).size(card.width.dp, z.menuRow.dp).clickable {
                val plugin = plugins.getOrNull(i - own)
                if (plugin != null) {
                    plugin.second()
                    onClose()
                } else {
                    onPick(row.label)
                }
            },
        )
        At(card.x + z.editorMenuIconX - row.iconBox / 2f, top + z.menuRow / 2f - row.iconBox / 2f, row.iconBox, row.iconBox) {
            Canvas(Modifier.fillMaxSize()) { drawIcon(row.icon, rgb(t.menuLabel), rgb(t.background3)) }
        }
        At(card.x + z.editorMenuLabelX, top, card.width - z.editorMenuLabelX, z.menuRow) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label(shown(row.label), z.editorMenuLabel, rgb(t.menuLabel)) }
        }
        y += z.menuRow
    }
}

@Composable
private fun FpsPopover(s: Session, vm: CanvasViewModel, w: Float, h: Float, tl: TimelineInfo, onClose: () -> Unit) {
    val t = Look.theme
    Scrim(onClose)
    val left = w - 310f
    val top = h - 50f - 80f - 14f
    Box(Modifier.offset(left.dp, top.dp).size(300.dp, 80.dp).popoverCard().blockTouches())
    At(left + 14f, top + 14f, 60f, 25f) { Label("FPS", 20f, rgb(t.foreground), semibold = true) }
    At(left + 300f - 14f - 40f, top + 14f, 40f, 25f) { Label(tl.fps.toString(), 18f, rgb(t.foreground)) }
    val change by rememberUpdatedState { v: Float ->
        s.setFps((1f + v * 59f).let { kotlin.math.round(it) }.toInt().toUInt())
        vm.changed()
    }
    At(left + 14f, top + 40f, 300f - 28f, 30f) {
        Canvas(
            Modifier.fillMaxSize().pointerInput(Unit) {
                fun at(x: Float) = (x / size.width).coerceIn(0f, 1f)
                awaitEachGesture {
                    val down = awaitFirstDown()
                    change(at(down.position.x))
                    drag(down.id) {
                        change(at(it.position.x))
                        it.consume()
                    }
                }
            },
        ) {
            val u = density
            val y = size.height / 2
            val x = size.width * (tl.fps.toFloat() - 1f) / 59f
            drawRoundRect(rgb(t.cardTrack), topLeft = Offset(0f, y - 2 * u), size = Size(size.width, 4 * u), cornerRadius = CornerRadius(2 * u))
            drawRoundRect(rgb(t.sliderFill), topLeft = Offset(0f, y - 2 * u), size = Size(x, 4 * u), cornerRadius = CornerRadius(2 * u))
            drawCircle(rgb(t.sliderFill), radius = 6 * u, center = Offset(x, y))
        }
    }
}

/** The breadcrumb while a symbol is open: the clip it was entered from, an arrow, the symbol's
 *  name; a press on its left half goes back (dimming the name while held). */
@Composable
private fun Crumb(s: Session, vm: CanvasViewModel, path: SymbolPath) {
    val t = Look.theme
    val z = Look.sizes
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current.density
    val style = TextStyle(fontSize = units(z.crumbLabel), fontFamily = Look.family)
    val wide = { text: String -> measurer.measure(text, style).size.width / density }
    val l = crumbLayout(wide(path.parent), wide(path.current))
    var held by remember { mutableStateOf(false) }
    val label = rgb(t.foreground).copy(alpha = 0.7f)
    Box(
        Modifier.offset(z.crumbX.dp, z.crumbY.dp).size(l.width.dp, z.crumbHeight.dp)
            .background(rgb(t.background4).copy(alpha = 0.92f), RoundedCornerShape(z.crumbRadius.dp)).blockTouches(),
    )
    val name: @Composable (String, Float, Float, Color) -> Unit = { text, x, w, colour ->
        At(z.crumbX + x, z.crumbY, w, z.crumbHeight) {
            Box(Modifier.fillMaxSize().clipToBounds(), contentAlignment = Alignment.CenterStart) { Label(text, z.crumbLabel, colour) }
        }
    }
    name(path.parent, l.arrowX - l.parentWidth - 12f, l.parentWidth, label.copy(alpha = if (held) 0.35f else 0.7f))
    At(z.crumbX + l.arrowX + z.crumbArrow / 2f - 1.5f * z.crumbArrow, z.crumbY + z.crumbHeight / 2f - 1.5f * z.crumbArrow, 3f * z.crumbArrow, 3f * z.crumbArrow) {
        Canvas(Modifier.fillMaxSize()) { drawIcon(Icon.DISCLOSURE_CLOSED, label, rgb(t.background4)) }
    }
    name(path.current, l.currentX, l.currentWidth, label)
    At(z.crumbX, z.crumbY, l.arrowX + z.crumbArrow / 2f, z.crumbHeight) {
        Box(
            Modifier.fillMaxSize().pointerInput(Unit) {
                detectTapGestures(
                    onPress = {
                        held = true
                        tryAwaitRelease()
                        held = false
                    },
                    onTap = { if (s.leaveSymbol()) vm.changed() },
                )
            },
        )
    }
}

/**
 * The keyboard's height (pixels) as it will be once it has come up or gone (the inset its animation
 * ends at, as the system tells the keyboard's end frame), so the editor moves with it in one go.
 */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
private fun keyboardComing(units: androidx.compose.ui.unit.Density): Int =
    androidx.compose.foundation.layout.WindowInsets.imeAnimationTarget.getBottom(units)

/** A save of the open project that failed, told once; a leave's offers to leave without saving. Nothing while there is none to tell. */
@Composable
private fun SaveTroubleAlert(vm: CanvasViewModel, w: Float, h: Float) {
    val trouble = vm.saveTrouble ?: return
    Alert(w, h, trouble.title, trouble.message, listOf("OK" to false) + listOfNotNull(trouble.leave?.let { it to true })) { picked ->
        vm.saveTrouble = null
        if (picked == 1) vm.leaveUnsaved()
    }
}

/** Work found beside the project as it opened that isn't in it, told once; Recover makes it a project of its own. Nothing while there is none to tell. */
@Composable
private fun KeptAsideAlert(vm: CanvasViewModel, w: Float, h: Float) {
    val told = vm.keptAside ?: return
    Alert(w, h, told.title, told.message, listOf("OK" to false) + listOfNotNull(told.recover?.let { it to false })) { picked ->
        vm.keptAside = null
        if (picked == 1) vm.recoverAside()
    }
}

/** A notice over the top of the canvas: whole for the core's hold time, then fading over its own
 *  time on the system's ease in and out; [count] tells one notice from the next of the same words. */
/** Over the editor while leaving it waits on its save: takes every touch; once [shown], says it is saving and how far it is ([says]: the core's words now), where notices show. */
@Composable
private fun LeavingBox(shown: Boolean, says: () -> String) {
    val t = Look.theme
    val z = Look.sizes
    Box(Modifier.fillMaxSize().blockTouches())
    if (!shown) return
    var text by remember { mutableStateOf(says()) }
    LaunchedEffect(Unit) {
        while (true) {
            text = says()
            kotlinx.coroutines.delay(200)
        }
    }
    Box(Modifier.fillMaxWidth().offset(0.dp, (z.topBar + z.noticeY - z.noticeHeight / 2f).dp), contentAlignment = Alignment.TopCenter) {
        Box(
            Modifier.height(z.noticeHeight.dp)
                .background(rgb(t.background0), RoundedCornerShape(z.noticeRadius.dp))
                .padding(horizontal = z.noticePadding.dp),
            contentAlignment = Alignment.Center,
        ) { Label(text, z.noticeText, rgb(t.foreground)) }
    }
}

@Composable
private fun NoticeBox(n: Notice, count: Int, onGone: () -> Unit) {
    val t = Look.theme
    val z = Look.sizes
    val fade = remember(count) { Animatable(1f) }
    LaunchedEffect(count) {
        val c = noticeEase()
        fade.animateTo(
            0f,
            tween(
                (n.fadeSeconds * 1000f).toInt(),
                delayMillis = (n.holdSeconds * 1000f).toInt(),
                easing = CubicBezierEasing(c[0], c[1], c[2], c[3]),
            ),
        )
        onGone()
    }
    Box(Modifier.fillMaxWidth().offset(0.dp, (z.topBar + z.noticeY - z.noticeHeight / 2f).dp), contentAlignment = Alignment.TopCenter) {
        Box(
            Modifier.height(z.noticeHeight.dp)
                .background(rgb(t.background0).copy(alpha = fade.value), RoundedCornerShape(z.noticeRadius.dp))
                .padding(horizontal = z.noticePadding.dp),
            contentAlignment = Alignment.Center,
        ) { Label(n.text, z.noticeText, rgb(t.foreground).copy(alpha = fade.value)) }
    }
}
