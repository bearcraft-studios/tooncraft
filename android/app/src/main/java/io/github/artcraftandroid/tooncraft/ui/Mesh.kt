package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.PointMode
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.MeshBar
import io.github.artcraftandroid.tooncraft.core.MeshMode
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.ToolPopover
import io.github.artcraftandroid.tooncraft.core.brushSizes
import io.github.artcraftandroid.tooncraft.core.toolPopoverPlace
import io.github.artcraftandroid.tooncraft.core.transformLooks

private val looks = transformLooks()
private val library = brushSizes()

/** A mesh point's handle [size] across at [c]: the transform handle's rings, scaled. */
private fun DrawScope.meshHandle(c: Offset, size: Float) {
    val u = density
    val k = size / looks.handle
    drawCircle(rgb(looks.handleOuter), size / 2f * u, c)
    drawCircle(rgb(looks.handleRing), (size / 2f - looks.handleRingWidth * k) * u, c)
    drawCircle(rgb(looks.handleMiddle), looks.handleMiddleSide * k / 2f * u, c)
}

/**
 * The mesh tool's mesh over the canvas: every triangle's edges (a white line under a thin coloured
 * one) and its points as handles, the one being dragged larger. All the core's.
 */
@Composable
fun MeshGizmoOverlay(s: Session, vm: CanvasViewModel) {
    val g = remember(vm.version, vm.moves) { s.meshGizmo() } ?: return
    Canvas(Modifier.fillMaxSize()) {
        val u = density
        // (all the lines at once: a mesh made by itself may have thousands)
        val ends = ArrayList<Offset>(g.edges.size * 2)
        for (e in g.edges) {
            ends.add(Offset(e.x0 * u, e.y0 * u))
            ends.add(Offset(e.x1 * u, e.y1 * u))
        }
        drawPoints(ends, PointMode.Lines, rgb(g.halo), g.haloWidth * u)
        drawPoints(ends, PointMode.Lines, rgb(g.line), g.lineWidth * u)
        g.points.forEachIndexed { i, p ->
            val dragged = g.dragged?.toInt() == i
            meshHandle(Offset(p.x * u, p.y * u), if (dragged) g.draggedPoint else g.point)
        }
    }
}

/** How many buttons the mesh tool's bar has. */
const val MESH_BAR_BUTTONS = 5

/**
 * The left bar while a mesh is selected ([bar], from the core), scrolled up by [scroll]: back (dimmer), add, cut,
 * transform and smudge. [onMode] is told which was tapped and its middle's height, for the add button's popover.
 */
@Composable
fun MeshToolBar(s: Session, vm: CanvasViewModel, bar: MeshBar, scroll: Float, onBack: () -> Unit, onMode: (MeshMode, Float) -> Unit) {
    val z = Look.sizes
    val t = Look.theme
    At(0f, z.topBar - scroll, z.button, z.button) {
        val source = remember { MutableInteractionSource() }
        Canvas(Modifier.fillMaxSize().clickable(interactionSource = source, indication = null) {
            s.meshBack()
            onBack()
            vm.changed()
        }) { drawIcon(Icon.TOOL_BACK, rgb(t.toolBack)) }
    }
    val modes = listOf(
        Triple(Icon.MESH_ADD, bar.add, MeshMode.ADD),
        Triple(Icon.MESH_CUT, bar.cut, MeshMode.CUT),
        Triple(Icon.MESH_TRANSFORM, bar.transform, MeshMode.TRANSFORM),
        Triple(Icon.MESH_SMUDGE, bar.smudge, MeshMode.SMUDGE),
    )
    modes.forEachIndexed { i, (icon, on, mode) ->
        val y = z.topBar + (i + 1) * z.button - scroll
        At(0f, y, z.button, z.button) {
            IconButton(icon, on = on, modifier = Modifier.fillMaxSize()) {
                s.pickMeshMode(mode)
                onMode(mode, y + z.button / 2f)
                vm.changed()
            }
        }
    }
}

/**
 * The add button's popover beside the tool bar, its arrow toward the button at [anchorY]: its title, then Point
 * Spacing and Generate Mesh (the core's rows). It stays open after a mesh is made, for another spacing to be tried.
 */
@Composable
fun AddMeshPopover(s: Session, vm: CanvasViewModel, w: Float, h: Float, anchorY: Float, onClose: () -> Unit) {
    val t = Look.theme
    val z = Look.sizes
    val l = remember(vm.version) { s.meshPopoverLooks() }
    val card = remember(vm.version) { s.meshCard() }
    // beside the tool bar, on its left when it is at the screen's right (left-handed)
    val side = remember(vm.version, w) { toolPopoverPlace(ToolPopover.ADD_MESH, w, s.appearance().leftHanded) }
    val left = side.left
    val lowest = z.topBar + library.libraryTopGap
    val highest = maxOf(h - library.libraryBottomGap - l.height, lowest)
    val top = (anchorY - l.height / 2f).coerceIn(lowest, highest)
    Scrim(onClose)
    Box(Modifier.offset(left.dp, top.dp).size(l.width.dp, l.height.dp).popoverCard().blockTouches())
    val ay = anchorY.coerceIn(top + 26f, top + l.height - 26f)
    SideArrow(side.tipX, ay, library.libraryArrowDepth, library.libraryArrowHalf, side.arrowRight)
    At(left + l.titleX, top, l.width - l.titleX, l.bar) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.CenterStart) { Label(l.title, l.titleSize, rgb(t.foreground), semibold = true) }
    }
    var y = top + l.bar
    for (spec in card.rows) {
        SettingRow(s, vm, left, y, l.width, false, card.id, spec, { _, _ -> }, {}, {})
        y += spec.height
    }
}
