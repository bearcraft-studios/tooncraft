package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.core.LabelFit
import io.github.artcraftandroid.tooncraft.core.NameHeights
import io.github.artcraftandroid.tooncraft.core.nameHeights
import io.github.artcraftandroid.tooncraft.core.rowLabelFits
import io.github.artcraftandroid.tooncraft.core.rowRoom
import io.github.artcraftandroid.tooncraft.core.segmentLabelFits
import io.github.artcraftandroid.tooncraft.core.unbrokenParts

/** The heights rows give their names, the core's. */
val nameSizes: NameHeights by lazy { nameHeights() }

@Composable
private fun styled(size: Float, weight: FontWeight): TextStyle =
    LocalTextStyle.current.merge(TextStyle(fontSize = units(size), fontFamily = Look.family, fontWeight = weight))

/** How wide [text] is on one line (pixels). */
private fun TextMeasurer.width(text: String, style: TextStyle): Int = measure(text, style, softWrap = false, maxLines = 1).size.width

/** The first of [ways] that holds the whole of [text] in [room] pixels, or the last. */
private fun fitting(measurer: TextMeasurer, text: String, style: TextStyle, ways: List<LabelFit>, room: Int, density: Density): LabelFit {
    val parts = unbrokenParts(text)
    return ways.drop(1).firstOrNull { way ->
        val sized = with(density) {
            style.copy(fontSize = way.size.dp.toSp(), lineHeight = if (way.lines > 1u) way.lineHeight.dp.toSp() else style.lineHeight)
        }
        val inner = (room - way.gap * density.density).toInt().coerceAtLeast(1)
        // no word is broken in two
        parts.all { measurer.width(it, sized) <= inner } &&
            !measurer.measure(text, sized, maxLines = way.lines.toInt(), constraints = Constraints(maxWidth = inner)).hasVisualOverflow
    } ?: ways.last()
}

/**
 * [text] whole in the width its place leaves it: on one line at its [size] where it fits, else by the
 * first of the core's [ways] that holds it (on two lines, smaller), and past the last an ellipsis. It
 * may be taller than its box, whose middle it keeps.
 */
@Composable
private fun Fitted(text: String, size: Float, colour: Color, weight: FontWeight, align: TextAlign, ways: () -> List<LabelFit>) {
    val style = styled(size, weight)
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    BoxWithConstraints {
        val room = constraints.maxWidth
        val way = remember(text, style, room, density) {
            if (measurer.width(text, style) <= room) null else fitting(measurer, text, style, ways(), room, density)
        }
        // (its box as wide as it is: aligned in it, a fraction of a pixel would move it)
        if (way == null) {
            Text(
                text,
                Modifier.wrapContentHeight(unbounded = true),
                color = colour,
                fontSize = units(size),
                fontFamily = Look.family,
                fontWeight = weight,
                maxLines = 1,
            )
        } else {
            Text(
                text,
                Modifier.widthIn(max = with(density) { (room - way.gap * density.density).toInt().coerceAtLeast(1).toDp() }).wrapContentHeight(unbounded = true),
                color = colour,
                fontSize = units(way.size),
                fontFamily = Look.family,
                fontWeight = weight,
                textAlign = align,
                lineHeight = if (way.lines > 1u) units(way.lineHeight) else style.lineHeight,
                maxLines = way.lines.toInt(),
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** A row's name (or a button's words, [align]ed in the middle), whole in its place in a row that has [height] for it. */
@Composable
fun FitName(text: String, size: Float, colour: Color, weight: FontWeight = FontWeight.Medium, height: Float = nameSizes.row, align: TextAlign = TextAlign.Start) =
    Fitted(text, size, colour, weight, align) { rowLabelFits(size, height) }

/** A segment's label, whole in its segment of a control with [height] inside. */
@Composable
fun FitSegment(text: String, size: Float, colour: Color, weight: FontWeight = FontWeight.Normal, height: Float = 28f) =
    Fitted(text, size, colour, weight, TextAlign.Center) { segmentLabelFits(size, height) }

/**
 * A row's name at its left and its value at its right, both whole: the core shares the width between
 * them where they don't both fit. Each is in the middle of its box, [nameBox] and [valueBox] tall
 * from the row's top (the whole row when none is given).
 */
@Composable
fun NameAndValue(
    name: String,
    value: String,
    valueSize: Float,
    colour: Color,
    valueColour: Color,
    modifier: Modifier = Modifier,
    size: Float = 14f,
    weight: FontWeight = FontWeight.Medium,
    height: Float = nameSizes.row,
    nameBox: Float? = null,
    valueBox: Float? = null,
) {
    val measurer = rememberTextMeasurer()
    val (nameStyle, valueStyle) = styled(size, weight) to styled(valueSize, FontWeight.Normal)
    val density = LocalDensity.current
    BoxWithConstraints(modifier) {
        val inner = constraints.maxWidth
        val (nameRoom, valueRoom) = remember(name, value, nameStyle, valueStyle, inner, density) {
            val (n, v) = measurer.width(name, nameStyle) to measurer.width(value, valueStyle)
            if (n + v <= inner) {
                n to v
            } else {
                val u = density.density
                val room = rowRoom(inner / u, n / u, v / u)
                // (rounded up, so that what just fits still does)
                val forValue = kotlin.math.ceil(room.value * u - 0.01f).toInt().coerceIn(0, inner)
                inner - forValue to forValue
            }
        }
        val part = { box: Float? -> if (box == null) Modifier.fillMaxSize() else Modifier.fillMaxWidth().height(box.dp) }
        Box(part(nameBox), contentAlignment = Alignment.CenterStart) {
            Box(Modifier.widthIn(max = with(density) { nameRoom.toDp() })) { FitName(name, size, colour, weight, height) }
        }
        Box(part(valueBox), contentAlignment = Alignment.CenterEnd) {
            Box(Modifier.widthIn(max = with(density) { valueRoom.toDp() })) { FitName(value, valueSize, valueColour, FontWeight.Normal, height, TextAlign.End) }
        }
    }
}

/** How wide [text] is on one line at [size] (units). */
@Composable
fun labelWidth(text: String, size: Float, weight: FontWeight = FontWeight.Normal): Float {
    val measurer = rememberTextMeasurer()
    val style = styled(size, weight)
    val density = LocalDensity.current
    return remember(text, style, density) { measurer.width(text, style) / density.density }
}
