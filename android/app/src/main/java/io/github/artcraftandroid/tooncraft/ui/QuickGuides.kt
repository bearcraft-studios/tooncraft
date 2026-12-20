package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotateRad
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.BrushCursor
import io.github.artcraftandroid.tooncraft.core.GuideShape
import io.github.artcraftandroid.tooncraft.core.QuickGuideView
import io.github.artcraftandroid.tooncraft.core.Session
import kotlinx.coroutines.flow.collectLatest

/** The brush's outline over the canvas while drawing or while a pen hovers, as the core places it. */
@Composable
fun BrushCursorOverlay(s: Session, vm: CanvasViewModel) {
    var cursor by remember { mutableStateOf<BrushCursor?>(null) }
    LaunchedEffect(s) {
        // looked for as a pointer or the session does something, then at every frame while it shows
        // (looked for at every frame of the display all along, it kept a tablet at work with nothing
        // touched, and took from playback)
        snapshotFlow { vm.version to vm.moves }.collectLatest {
            do {
                cursor = s.brushCursor()
                if (cursor != null) withFrameNanos { }
            } while (cursor != null)
        }
    }
    val c = cursor ?: return
    Canvas(Modifier.fillMaxSize()) {
        val k = density
        val ink = Color.Black.copy(alpha = c.opacity.coerceIn(0f, 1f))
        if (c.outline.isEmpty()) {
            // a round tip: its ellipse
            rotateRad(c.angle, Offset(c.x * k, c.y * k)) {
                drawOval(
                    ink,
                    topLeft = Offset((c.x - c.width / 2f) * k, (c.y - c.height / 2f) * k),
                    size = Size(c.width * k, c.height * k),
                    style = Stroke(c.line * k),
                )
            }
        } else {
            // any other tip: the loops round its picture, as the core lays them
            val path = Path()
            for (loop in c.outline) {
                loop.forEachIndexed { i, p -> if (i == 0) path.moveTo(p.x * k, p.y * k) else path.lineTo(p.x * k, p.y * k) }
                path.close()
            }
            drawPath(path, ink, style = Stroke(c.line * k))
        }
    }
}

/** The quick guide's card: the dim, the card, its words, its picture, Skip, the dots and Next / Done. */
@Composable
fun QuickGuideCard(s: Session, vm: CanvasViewModel, w: Float, h: Float) {
    var view by remember { mutableStateOf<QuickGuideView?>(null) }
    LaunchedEffect(s, w, h, vm.version) {
        // its picture moves: looked at every frame while it shows
        while (true) {
            view = s.quickGuide(w, h)
            if (view == null) break
            withFrameNanos { }
        }
    }
    val v = view ?: return
    val measurer = rememberTextMeasurer()
    // the dim takes every touch from the editor; a tap on it beside the card: on its last page it goes
    Box(
        Modifier.fillMaxSize().background(Color.Black.copy(alpha = v.dim)).blockTouches()
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {
                s.quickGuideOutside()
                vm.changed()
            },
    )
    // a card waiting under this one peeks out above it
    v.behind?.let { b ->
        val corner = v.radius * b.width / maxOf(v.card.width, 1f)
        Box(Modifier.offset(b.x.dp, b.y.dp).size(b.width.dp, b.height.dp).background(rgb(v.behindFill), RoundedCornerShape(corner.dp)))
    }
    val card = v.card
    Box(Modifier.offset(card.x.dp, card.y.dp).size(card.width.dp, card.height.dp).background(rgb(v.fill), RoundedCornerShape(v.radius.dp)).blockTouches())
    fun label(b: io.github.artcraftandroid.tooncraft.core.Bounds, text: String, size: Float, colour: Color, weight: FontWeight, centre: Alignment = Alignment.CenterStart) =
        @Composable {
            At(b.x, b.y, b.width, b.height) {
                Box(Modifier.fillMaxSize(), contentAlignment = centre) {
                    Text(text, color = colour, fontSize = units(size), fontFamily = Look.family, fontWeight = weight)
                }
            }
        }
    label(v.captionBox, v.caption, v.captionSize, rgb(v.foreground), FontWeight.SemiBold)()
    label(v.titleBox, v.title, v.titleSize, rgb(v.foreground), FontWeight.SemiBold)()
    if (v.text.isNotEmpty()) label(v.textBox, v.text, v.textSize, rgb(v.textColour), FontWeight.Medium, Alignment.TopStart)()
    val p = v.picture
    Canvas(Modifier.offset(p.x.dp, p.y.dp).size(p.width.dp, p.height.dp).clipToBounds()) {
        val k = v.pictureScale * density
        fun at(x: Float, y: Float) = Offset(x * k, y * k)
        for (shape in v.shapes) when (shape) {
            is GuideShape.Rect -> drawRoundRect(
                rgb(shape.colour).copy(alpha = shape.alpha), at(shape.x, shape.y), Size(shape.width * k, shape.height * k),
                CornerRadius(shape.radius * k),
            )
            is GuideShape.Ellipse -> drawOval(
                rgb(shape.colour).copy(alpha = shape.alpha), at(shape.x, shape.y), Size(shape.width * k, shape.height * k),
            )
            is GuideShape.Line -> {
                val path = Path()
                shape.points.chunked(2).forEachIndexed { i, q ->
                    if (q.size == 2) if (i == 0) path.moveTo(q[0] * k, q[1] * k) else path.lineTo(q[0] * k, q[1] * k)
                }
                if (shape.closed) path.close()
                val dash = if (shape.dash > 0f) PathEffect.dashPathEffect(floatArrayOf(shape.dash * k, shape.dash * k)) else null
                drawPath(path, rgb(shape.colour).copy(alpha = shape.alpha), style = Stroke(shape.width * k, cap = StrokeCap.Round, pathEffect = dash))
            }
            is GuideShape.Skyline -> {
                // filled down to its base, the strip under each step
                val q = shape.points.chunked(2).filter { it.size == 2 }
                val base = q.firstOrNull()?.get(1) ?: 0f
                val path = Path()
                q.forEachIndexed { i, pt -> if (i == 0) path.moveTo(pt[0] * k, base * k) else path.lineTo(pt[0] * k, pt[1] * k) }
                q.lastOrNull()?.let { path.lineTo(it[0] * k, base * k) }
                path.close()
                drawPath(path, rgb(shape.colour).copy(alpha = shape.alpha))
            }
            is GuideShape.Label -> {
                val r = measurer.measure(shape.text, TextStyle(fontSize = (shape.size * k).toSp(), fontFamily = Look.family))
                drawText(r, rgb(shape.colour).copy(alpha = shape.alpha), Offset(shape.x * k, shape.y * k - r.size.height / 2f))
            }
        }
    }
    v.skip?.let { b ->
        label(b, "Skip", v.buttonSize, rgb(v.buttonColour), FontWeight.Normal)()
        At(b.x, b.y, b.width, b.height) {
            Box(Modifier.fillMaxSize().clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {
                s.quickGuideSkip()
                vm.changed()
            })
        }
    }
    v.dots.forEachIndexed { i, d ->
        val alpha = if (i.toUInt() == v.page) 1f else 0.5f
        At(d.x - 3f, d.y - 3f, d.width + 6f, d.height + 6f) {
            Box(Modifier.fillMaxSize().clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {
                s.quickGuidePage(i.toUInt())
                vm.changed()
            }, contentAlignment = Alignment.Center) {
                Box(Modifier.size(d.width.dp).background(rgb(v.buttonColour).copy(alpha = alpha), CircleShape))
            }
        }
    }
    label(v.next, v.nextLabel, v.buttonSize, rgb(v.buttonColour), FontWeight.Normal, Alignment.CenterEnd)()
    At(v.next.x, v.next.y, v.next.width, v.next.height) {
        Box(Modifier.fillMaxSize().clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {
            s.quickGuideNext()
            vm.changed()
        })
    }
}
