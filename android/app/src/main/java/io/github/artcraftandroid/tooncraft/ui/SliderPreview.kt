package io.github.artcraftandroid.tooncraft.ui

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.BarSliderLift
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.Thumbnail
import io.github.artcraftandroid.tooncraft.core.sliderPreviewLook
import io.github.artcraftandroid.tooncraft.core.sliderPreviewPlace
import java.nio.ByteBuffer

/**
 * The top bar's Size or Strength slider's preview while open: which slider ([strength]), where it
 * is ([left], [bottom], [width]), and whether it stays after a tap on the knob ([kept]).
 */
data class SliderPreviewAt(val strength: Boolean, val left: Float, val bottom: Float, val width: Float, val kept: Boolean = false)

/** The preview after a press on the Size ([strength]: Strength) slider: opened where the core shows one. */
fun sliderPreviewPressed(s: Session, strength: Boolean, left: Float, bottom: Float, width: Float): SliderPreviewAt? =
    if (s.sliderPreviews(strength)) SliderPreviewAt(strength, left, bottom, width) else null

/** The preview [open] after the slider was let go as [lift] says: kept after a tap on the knob, else gone. */
fun sliderPreviewLifted(open: SliderPreviewAt?, strength: Boolean, lift: BarSliderLift): SliderPreviewAt? = when {
    open == null || open.strength != strength -> open
    lift.tap -> open.copy(kept = true)
    else -> null
}

private fun Thumbnail.bitmap(): ImageBitmap {
    val bitmap = Bitmap.createBitmap(width.toInt(), height.toInt(), Bitmap.Config.ARGB_8888)
    bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(pixels))
    return bitmap.asImageBitmap()
}

/**
 * The preview's card on a screen [w] across: the core's picture and value; while held it takes no
 * touches, kept after a tap a touch outside closes it and a tap on it types into the value.
 */
@Composable
fun SliderPreviewPopover(s: Session, vm: CanvasViewModel, w: Float, at: SliderPreviewAt, onClose: () -> Unit) {
    val look = remember { sliderPreviewLook() }
    val density = LocalDensity.current.density
    val side = (look.side * density).toInt().coerceAtLeast(1).toUInt()
    val preview = remember(vm.version, at.strength, side) { s.sliderPreview(at.strength, side) }
    if (preview == null) {
        androidx.compose.runtime.SideEffect { onClose() }
        return
    }
    val picture = remember(preview) { preview.picture.bitmap() }
    val place = remember(at, w) { sliderPreviewPlace(at.left, at.width, at.bottom, w) }
    val x = place.getOrElse(0) { 0f }
    val y = place.getOrElse(1) { 0f }
    var typed by remember(at.kept) { mutableStateOf<String?>(null) }
    if (at.kept) Scrim(onClose)
    val card = Modifier.offset(x.dp, y.dp).size(look.side.dp, look.side.dp).popoverCard()
    Box(
        if (at.kept) {
            card.clickable(remember { MutableInteractionSource() }, indication = null) {
                if (typed == null) typed = preview.label
            }
        } else {
            card
        },
    ) {
        Image(picture, null, Modifier.fillMaxSize().clip(RoundedCornerShape(look.radius.dp)))
        val colour = rgb(look.labelColour)
        val text = typed
        Box(
            Modifier.align(Alignment.BottomCenter).offset(y = (-look.labelBottom).dp).fillMaxWidth().size(look.side.dp, look.labelHeight.dp),
            contentAlignment = Alignment.Center,
        ) {
            if (text == null) {
                Label(preview.label, look.labelSize, colour, semibold = true)
            } else {
                val focus = remember { FocusRequester() }
                var focused by remember { mutableStateOf(false) }
                EndCaretField(
                    text,
                    { v ->
                        typed = v
                        if (s.typeSliderValue(at.strength, v)) vm.changed()
                    },
                    Modifier.fillMaxWidth().focusRequester(focus).onFocusChanged {
                        if (focused && !it.isFocused) typed = null
                        focused = it.isFocused
                    },
                    singleLine = true,
                    textStyle = TextStyle(color = colour, fontSize = units(look.labelSize), fontFamily = Look.family, fontWeight = FontWeight.SemiBold, textAlign = TextAlign.Center),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { typed = null }),
                    cursorBrush = SolidColor(colour),
                )
                LaunchedEffect(Unit) { focus.requestFocus() }
            }
        }
    }
}
