package io.github.artcraftandroid.tooncraft.ui

import android.content.res.AssetManager
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitVerticalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.verticalDrag
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.core.ChromeSizes
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.IconShape
import io.github.artcraftandroid.tooncraft.core.ProjectsColours
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.Theme
import io.github.artcraftandroid.tooncraft.core.chromeSizes
import io.github.artcraftandroid.tooncraft.core.flingStep
import io.github.artcraftandroid.tooncraft.core.flingVelocity
import io.github.artcraftandroid.tooncraft.core.iconShapes
import io.github.artcraftandroid.tooncraft.core.projectsColoursFor
import io.github.artcraftandroid.tooncraft.core.themeFor
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/**
 * The core's sizes, read once; the colours of the theme Settings picks, as Compose state, so what
 * reads them in composition or in a draw is drawn again when the theme changes; the interface font.
 */
object Look {
    var theme: Theme by mutableStateOf(themeFor(false))
        private set

    /** The projects screen's, the New Project sheet's and the Library's colours in that theme. */
    var projects: ProjectsColours by mutableStateOf(projectsColoursFor(false))
        private set

    val sizes: ChromeSizes = chromeSizes()

    /** Settings' Theme is Light, as the session last said. */
    var light = false
        private set

    /** Settings' Checker Pattern in Thumbnails, as the session last said (off: the plain paper behind them). */
    var checkerThumbnails by mutableStateOf(true)
        private set

    /** Takes Settings' Theme from [session]: every colour read from now on is that theme's. */
    fun follow(session: Session) {
        checkerThumbnails = session.appearance().checkerThumbnails
        val now = session.lightTheme()
        // a plugin's accent (its ui.look), shaded as the theme shades its own
        val plugin = session.pluginLook().accent
        if (now != light || plugin != accent) {
            light = now
            accent = plugin
            theme = if (plugin != null) io.github.artcraftandroid.tooncraft.core.pluginTheme(now, plugin) else themeFor(now)
            projects = projectsColoursFor(now)
        }
    }

    /** A plugin's accent as the session last said (none: the theme's own). */
    private var accent: UInt? = null

    /** Inter (regular, medium, semibold, bold), from the app's assets; the system's until loaded. */
    var family: FontFamily = FontFamily.Default
        private set

    fun loadFonts(assets: AssetManager) {
        family = FontFamily(
            Font("fonts/Inter-Regular.ttf", assets, FontWeight.Normal),
            Font("fonts/Inter-Medium.ttf", assets, FontWeight.Medium),
            Font("fonts/Inter-SemiBold.ttf", assets, FontWeight.SemiBold),
            Font("fonts/Inter-Bold.ttf", assets, FontWeight.Bold),
        )
    }

    private val shapes = HashMap<Icon, List<IconShape>>()

    fun shapes(icon: Icon): List<IconShape> = shapes.getOrPut(icon) { iconShapes(icon) }
}

/** A `0xRRGGBB` colour from the core. */
fun rgb(hex: UInt): Color = Color(0xFF000000.toInt() or hex.toInt())

/**
 * Text and marks on a row whose ground is [under]: the selected row's in the selected foreground
 * (white on the light theme's accent), others in the foreground.
 */
fun inkOn(under: UInt): UInt = Look.theme.let { if (under == it.rowSelected) it.selectedForeground else it.foreground }

/** A row's icon button (its eye): [icon] in [colour] over the row's ground [under]. */
@Composable
fun RowIconButton(icon: Icon, colour: Color, under: Color, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    Canvas(modifier.clickable(interactionSource = source, indication = null, onClick = onClick)) {
        drawIcon(icon, colour, under)
    }
}

/** Text sized in interface units (dp), not scaled by the system's font size. */
@Composable
fun units(size: Float): TextUnit = with(LocalDensity.current) { size.dp.toSp() }

/**
 * Draws the core's `icon` centred in this scope, in [colour]: its outlines filled even-odd, so its
 * holes show what is under it ([under], what it sits on, is no longer needed to paint them).
 */
@Suppress("UNUSED_PARAMETER")
fun DrawScope.drawIcon(icon: Icon, colour: Color, under: Color = rgb(Look.theme.background2)) {
    val s = minOf(size.width, size.height) / 50f
    val ox = center.x - 25f * s
    val oy = center.y - 25f * s
    for (shape in Look.shapes(icon)) {
        val path = Path().apply { fillType = PathFillType.EvenOdd }
        var from = 0
        for (end in shape.ends) {
            val to = end.toInt()
            for (k in from until to) {
                val x = ox + shape.points[2 * k] * s
                val y = oy + shape.points[2 * k + 1] * s
                if (k == from) path.moveTo(x, y) else path.lineTo(x, y)
            }
            path.close()
            from = to
        }
        drawPath(path, colour.copy(alpha = colour.alpha * shape.alpha))
    }
}

/** Places [content] at ([x], [y]) sized [w] by [h], interface units. */
@Composable
fun At(x: Float, y: Float, w: Float, h: Float, content: @Composable () -> Unit) {
    Box(Modifier.offset(x.dp, y.dp).size(w.dp, h.dp), contentAlignment = Alignment.Center) { content() }
}

/**
 * A drag's movement as it goes (units, positive up or left), to tell how fast it was going when let
 * go: the core works that out from its last stretch.
 */
class DragSpeed {
    private val times = ArrayList<Double>()
    private val offsets = ArrayList<Float>()
    private var total = 0f

    fun moved(uptimeMillis: Long, by: Float) {
        total += by
        times += uptimeMillis / 1000.0
        offsets += total
        if (times.size > 64) {
            times.removeAt(0)
            offsets.removeAt(0)
        }
    }

    /** Units a second as it was let go (0 if it was held still first). */
    fun velocity(): Float = flingVelocity(times, offsets)
}

/** A list gliding on after a drag let go while moving, as the core's steps say; a press stops it. */
class Glide {
    private var job: Job? = null

    fun stop() {
        job?.cancel()
        job = null
    }

    /** Glides from [velocity] (units a second), each frame's distance handed to [onStep], until it stops. */
    fun start(scope: CoroutineScope, velocity: Float, onStep: (Float) -> Unit) {
        stop()
        if (velocity == 0f) return
        job = scope.launch {
            var v = velocity
            var last = withFrameNanos { it }
            while (v != 0f) {
                withFrameNanos { now ->
                    val step = flingStep(v, (now - last) / 1e9f)
                    last = now
                    onStep(step.distance)
                    v = step.velocity
                }
            }
        }
    }
}

/**
 * The scrolling window round a control: whether it has more than it shows, and how to scroll it by
 * a number of units (positive up). A slider hands it a drag that goes up or down.
 */
class PanelScroll(val canScroll: Boolean, val scroll: (Float) -> Unit)

/** The scrolling window the controls drawn now sit in, if any. */
val LocalPanelScroll = staticCompositionLocalOf<PanelScroll?> { null }

/**
 * A window at [x], [y], [w] × [h] onto [content], which is placed in screen units as if the window
 * weren't there: only the part inside shows and takes presses. With [onScroll], a drag up or down
 * in it that its controls don't take scrolls (the units moved, positive up); [canScroll] says
 * whether it has more than it shows (its sliders then leave a drag up or down to it).
 */
@Composable
fun Window(x: Float, y: Float, w: Float, h: Float, onScroll: ((Float) -> Unit)? = null, canScroll: Boolean = true, content: @Composable () -> Unit) {
    var m = Modifier.offset(x.dp, y.dp).size(w.coerceAtLeast(0f).dp, h.coerceAtLeast(0f).dp).clipToBounds()
    val latest by rememberUpdatedState(onScroll)
    val scope = rememberCoroutineScope()
    val glide = remember { Glide() }
    if (onScroll != null) {
        // a drag up or down scrolls, then glides on once let go while moving; a press stops a glide
        m = m.pointerInput(Unit) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                glide.stop()
                val speed = DragSpeed()
                val started = awaitVerticalTouchSlopOrCancellation(down.id) { change, over ->
                    change.consume()
                    latest?.invoke(-over / density)
                    speed.moved(change.uptimeMillis, -over / density)
                } ?: return@awaitEachGesture
                val ended = verticalDrag(started.id) { change ->
                    val dy = change.positionChange().y
                    change.consume()
                    latest?.invoke(-dy / density)
                    speed.moved(change.uptimeMillis, -dy / density)
                }
                if (ended) {
                    currentEvent.changes.firstOrNull()?.let { speed.moved(it.uptimeMillis, 0f) }
                    glide.start(scope, speed.velocity()) { d -> latest?.invoke(d) }
                }
            }
        }
    }
    val panel = remember(canScroll, onScroll != null) { if (onScroll != null) PanelScroll(canScroll) { d -> latest?.invoke(d) } else null }
    Box(m) {
        Box(Modifier.wrapContentSize(Alignment.TopStart, unbounded = true).offset((-x).dp, (-y).dp)) {
            CompositionLocalProvider(LocalPanelScroll provides panel) { content() }
        }
    }
}

/**
 * A square button with an icon, a highlight behind it when [on] (in [lit]: the theme's highlight
 * unless given, the loop button's own); [onLongClick] for a long press.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun IconButton(
    icon: Icon,
    on: Boolean = false,
    enabled: Boolean = true,
    modifier: Modifier = Modifier,
    lit: UInt = Look.theme.highlight,
    onLongClick: (() -> Unit)? = null,
    onClick: () -> Unit,
) {
    val t = Look.theme
    val source = remember { MutableInteractionSource() }
    val press = modifier.combinedClickable(
        enabled = enabled,
        interactionSource = source,
        indication = null,
        onLongClick = onLongClick,
        onClick = onClick,
    )
    Canvas(press) {
        if (on) {
            val inset = (Look.sizes.button - Look.sizes.highlight) / 2f * density
            val side = minOf(size.width, size.height) - 2 * inset
            drawRoundRect(
                rgb(lit),
                topLeft = Offset(center.x - side / 2, center.y - side / 2),
                size = Size(side, side),
                cornerRadius = CornerRadius(Look.sizes.highlightRadius * density),
            )
        }
        val colour = when {
            !enabled -> rgb(t.disabled)
            on -> rgb(t.selectedForeground)
            else -> rgb(t.icon)
        }
        drawIcon(icon, colour, rgb(if (on) lit else t.background2))
    }
}

/**
 * A label in the bars' look, one line, its middle on its box's: a box lower than the line (a title's,
 * as tall as its letters are said to be) cuts nothing off it. [overflow]: kept on one line past its
 * box, centred on it, rather than broken at a space; [shorten]: ended with an ellipsis where its box
 * ends instead (a name somebody gave).
 */
@Composable
fun Label(text: String, size: Float, colour: Color, semibold: Boolean = false, overflow: Boolean = false, shorten: Boolean = false) {
    Text(
        text,
        color = colour,
        fontSize = units(size),
        fontFamily = Look.family,
        fontWeight = if (semibold) FontWeight.SemiBold else FontWeight.Normal,
        maxLines = 1,
        softWrap = !overflow && !shorten,
        overflow = if (shorten) TextOverflow.Ellipsis else TextOverflow.Clip,
        modifier = (if (overflow) Modifier.wrapContentWidth(unbounded = true) else Modifier).wrapContentHeight(unbounded = true),
    )
}

/** A segmented control's label: medium, the size the core gives every segmented control. */
@Composable
fun SegmentLabel(text: String, colour: Color) {
    Text(text, color = colour, fontSize = units(Look.sizes.segmentLabel), fontFamily = Look.family, fontWeight = FontWeight.Medium, maxLines = 1)
}
