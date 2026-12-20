package io.github.artcraftandroid.tooncraft.ui

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.GizmoPoint
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.TextMenuItem
import io.github.artcraftandroid.tooncraft.core.textLooks
import io.github.artcraftandroid.tooncraft.core.textMenuIcon
import io.github.artcraftandroid.tooncraft.core.textMenuLabel
import kotlinx.coroutines.delay

private val textLook = textLooks()

/** A colour given as 0xAARRGGBB. */
private fun argb(v: UInt): Color = Color(v.toInt())

/** The system clipboard's text, if it holds any. */
fun clipboardText(context: Context): String? {
    val clipboard = context.getSystemService(ClipboardManager::class.java) ?: return null
    val clip = clipboard.primaryClip ?: return null
    if (clip.itemCount == 0) return null
    return clip.getItemAt(0).coerceToText(context)?.toString()?.takeIf { it.isNotEmpty() }
}

/** Whether the system clipboard holds text (without reading it). */
private fun clipboardHasText(context: Context): Boolean {
    val clipboard = context.getSystemService(ClipboardManager::class.java) ?: return false
    val d = clipboard.primaryClipDescription ?: return false
    return clipboard.hasPrimaryClip() && (d.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN) || d.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML))
}

/** Puts [text] on the system clipboard. */
fun copyToClipboard(context: Context, text: String) {
    context.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText("text", text))
}

/**
 * The box over the text being edited: the composed part's and the selection's highlights, the
 * frame, the caret while it is on (it blinks by the core's clock), the selection's bars with their
 * knobs (the first's on its top, the last's under its bottom), then the width handles.
 */
@Composable
fun TextGizmoOverlay(s: Session, vm: CanvasViewModel) {
    var blink by remember { mutableIntStateOf(0) }
    // (the box is the same whatever the clipboard holds: the menu asks it)
    val g = remember(vm.version, vm.moves, blink) { s.textGizmo(false) } ?: return
    if (g.caret.isNotEmpty()) {
        LaunchedEffect(blink, vm.version) {
            delay((g.caretFlipIn * 1000f).toLong().coerceAtLeast(10L))
            blink++
        }
    }
    val l = textLook
    Canvas(Modifier.fillMaxSize()) {
        val u = density
        fun o(p: GizmoPoint) = Offset(p.x * u, p.y * u)
        fun quad(corners: List<GizmoPoint>, colour: Color) {
            if (corners.isEmpty()) return
            drawPath(Path().apply {
                moveTo(corners[0].x * u, corners[0].y * u)
                for (c in corners.drop(1)) lineTo(c.x * u, c.y * u)
                close()
            }, colour)
        }
        for (q in g.marked) quad(q.corners, argb(l.marked))
        for (q in g.selection) quad(q.corners, argb(l.highlight))
        val ring = g.frame
        for (i in ring.indices) drawLine(argb(l.frameColour), o(ring[i]), o(ring[(i + 1) % ring.size]), l.frameWidth * u)
        if (g.caretOn && g.caret.size == 2) drawLine(argb(g.caretColour), o(g.caret[0]), o(g.caret[1]), l.caretWidth * u)
        g.bars.chunked(2).forEachIndexed { k, bar ->
            if (bar.size == 2) {
                val top = o(bar[0])
                val bottom = o(bar[1])
                drawLine(argb(l.bar), top, bottom, l.barWidth * u)
                val d = bottom - top
                val len = d.getDistance().coerceAtLeast(1e-3f)
                val along = Offset(d.x / len, d.y / len) * (l.knobRadius * u)
                drawCircle(argb(l.bar), l.knobRadius * u, if (k == 0) top - along else bottom + along)
            }
        }
        for (h in g.handles) gizmoHandle(h)
    }
}

/**
 * The edit menu while it is open, pointing down at the caret (or where the selection was tapped):
 * a row per item, its icon and label. A pick does it (Copy and Cut put the text on the clipboard,
 * Paste takes the clipboard's). Presses beside it go on to the canvas, as the box takes them.
 */
@Composable
fun TextMenuPopover(s: Session, vm: CanvasViewModel, screenW: Float) {
    val context = LocalContext.current
    // the clipboard asked (the system's own process answers) only while a text is edited and its menu
    // would open: it was asked twice at every change drawn, whatever the tool in hand
    val g = remember(vm.version) {
        if (s.textGizmo(true)?.menu.isNullOrEmpty()) null else s.textGizmo(clipboardHasText(context))
    } ?: return
    if (g.menu.isEmpty()) return
    val t = Look.theme
    val l = textLook
    val h = 16f + l.menuRow * g.menu.size
    CardAbove(screenW, g.menuAt.x, g.menuAt.y, l.menuWidth, h, onClose = null) { left, top ->
        g.menu.forEachIndexed { k, item ->
            At(left, top + 8f + l.menuRow * k, l.menuWidth, l.menuRow) {
                Box(
                    Modifier.fillMaxSize().clickable {
                        val paste = if (item == TextMenuItem.PASTE) clipboardText(context) else null
                        s.textMenuPick(item, paste)?.let { copyToClipboard(context, it) }
                        vm.changed()
                    },
                ) {
                    val iconTop = (l.menuRow - 30f) / 2f
                    Canvas(Modifier.offset(7.dp, iconTop.dp).size(30.dp, 30.dp)) {
                        drawIcon(textMenuIcon(item), rgb(t.menuLabel), rgb(t.background3))
                    }
                    Box(Modifier.fillMaxSize().padding(start = 40.dp), contentAlignment = Alignment.CenterStart) {
                        Label(textMenuLabel(item), 16f, rgb(t.menuLabel))
                    }
                }
            }
        }
    }
}
