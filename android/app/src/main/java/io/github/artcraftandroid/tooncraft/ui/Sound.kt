package io.github.artcraftandroid.tooncraft.ui

import android.Manifest
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import io.github.artcraftandroid.tooncraft.audio.SoundServices
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.RecordingStage
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.SoundAddItem
import io.github.artcraftandroid.tooncraft.core.meterColour
import io.github.artcraftandroid.tooncraft.core.recordingDeniedText
import io.github.artcraftandroid.tooncraft.core.recordingSheetWidth
import io.github.artcraftandroid.tooncraft.core.recordingSizes
import io.github.artcraftandroid.tooncraft.core.recordingTitle
import io.github.artcraftandroid.tooncraft.core.soundAddLabel
import io.github.artcraftandroid.tooncraft.core.soundAddMenu
import io.github.artcraftandroid.tooncraft.core.soundAddTitle

/**
 * The speaker on the editor, running while the open scene has sound; resting while the app is out
 * of sight (told by the activity's lifecycle itself: nothing is composed then). Composed whatever
 * the editor shows, fullscreen too: taken out with the bars, it went quiet as they hid.
 */
@Composable
fun SoundSpeaker(s: Session, hasSound: Boolean) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(hasSound, lifecycle) {
        val out = if (hasSound) SoundServices.Output(s.soundOut()) else null
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_STOP -> out?.rest(true)
                Lifecycle.Event.ON_START -> out?.rest(false)
                else -> Unit
            }
        }
        lifecycle.addObserver(observer)
        onDispose {
            lifecycle.removeObserver(observer)
            out?.stop()
        }
    }
}

/**
 * Sound on the editor's bars: the Add Audio alert and its imports, and the Audio Recording sheet
 * with the microphone (the speaker is [SoundSpeaker]'s). What any of it means is the core's.
 */
@Composable
fun SoundLayer(s: Session, vm: CanvasViewModel, version: Int, w: Float, h: Float, addAlert: Boolean, onAlertClosed: () -> Unit) {
    val context = LocalContext.current
    // the sound (or movie) copied where the core reads it, then taken in under the progress sheet
    val importer = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        Thread {
            vm.whileOpen {
                s.startImport(io.github.artcraftandroid.tooncraft.core.ImportFor.AUDIO, copyPicked(context, listOf(uri)))
                vm.changed()
            }
        }.start()
    }
    val asker = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        s.recordingPermission(granted)
        vm.changed()
    }
    if (addAlert) {
        val items = soundAddMenu()
        val buttons = items.map { soundAddLabel(it) to false } + ("Cancel" to false)
        Alert(w, h, soundAddTitle(), "", buttons) { i ->
            onAlertClosed()
            when (items.getOrNull(i)) {
                SoundAddItem.RECORD -> {
                    s.recordingOpen()
                    asker.launch(Manifest.permission.RECORD_AUDIO)
                }
                SoundAddItem.IMPORT_FILES -> importer.launch(arrayOf("audio/*", "video/*"))
                SoundAddItem.IMPORT_PHOTOS -> importer.launch(arrayOf("video/*"))
                null -> {}
            }
            vm.changed()
        }
    }
    RecordingSheet(s, vm, version, w, h)
}

/** The Audio Recording sheet while open: the title, the name, two meters and the red button. */
@Composable
private fun RecordingSheet(s: Session, vm: CanvasViewModel, version: Int, w: Float, h: Float) {
    val view = remember(version) { s.recordingView() } ?: return
    if (view.stage == RecordingStage.DENIED) {
        val text = recordingDeniedText()
        Alert(w, h, text.getOrElse(0) { "" }, text.getOrElse(1) { "" }, listOf("OK" to false)) {
            s.recordingClose()
            vm.changed()
        }
        return
    }
    // the microphone while recording; the meters redrawn as it fills
    DisposableEffect(view.recording) {
        val input = if (view.recording) SoundServices.Input(s) else null
        onDispose { input?.stop() }
    }
    LaunchedEffect(view.recording) {
        while (view.recording) {
            kotlinx.coroutines.delay(33)
            vm.changed()
        }
    }
    val z = recordingSizes()
    val t = Look.theme
    val source = remember { MutableInteractionSource() }
    Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = t.dim.toInt() / 255f)).clickable(interactionSource = source, indication = null) {
        s.recordingClose()
        vm.changed()
    })
    val wide = recordingSheetWidth(w)
    val left = (w - wide) / 2f
    val top = (h - z.height) / 2f
    Box(Modifier.offset(left.dp, top.dp).size(wide.dp, z.height.dp).clip(RoundedCornerShape(z.corner.dp)).background(rgb(t.background3)).blockTouches()) {
        Box(Modifier.offset(z.titleInset.dp, z.titleTop.dp).size((wide - 2 * z.titleInset).dp, z.titleHeight.dp), contentAlignment = Alignment.CenterStart) {
            Label(recordingTitle(), z.titleSize, rgb(t.foreground))
        }
        val iw = wide - 2 * z.stackSide
        val gap = ((z.height - z.stackTop - z.stackBottom - z.nameHeight - z.metersHeight - z.button) / 2f).coerceAtLeast(0f)
        val nameTop = z.stackTop
        Box(Modifier.offset(z.stackSide.dp, nameTop.dp).size(iw.dp, z.nameHeight.dp), contentAlignment = Alignment.Center) {
            if (view.nameEditable) {
                var text by remember(view.stage) { mutableStateOf(view.name) }
                EndCaretField(
                    text,
                    { text = it; s.setRecordingName(it) },
                    singleLine = true,
                    textStyle = TextStyle(color = rgb(t.foreground), fontSize = z.nameSize.sp, textAlign = TextAlign.Center),
                )
            } else {
                Label(view.name, z.nameSize, rgb(t.foreground))
            }
        }
        val metersTop = nameTop + z.nameHeight + gap
        Canvas(Modifier.offset(z.stackSide.dp, metersTop.dp).size(iw.dp, z.metersHeight.dp)) {
            meter(0f, z.meterHeight * density, view.left.toInt())
            meter(size.height - z.meterHeight * density, z.meterHeight * density, view.right.toInt())
        }
        val buttonTop = metersTop + z.metersHeight + gap
        val red = Color(0xFFF46767).copy(alpha = if (view.buttonEnabled) 1f else 0.35f)
        Box(
            Modifier.offset(((wide - z.button) / 2f).dp, buttonTop.dp).size(z.button.dp).clip(CircleShape).background(red).clickable(enabled = view.buttonEnabled) {
                if (view.recording) s.recordingStop() else s.recordingStart()
                vm.changed()
            },
        ) {
            Canvas(Modifier.fillMaxSize()) { drawIcon(if (view.recording) Icon.STOP else Icon.MICROPHONE, Color.White, red) }
        }
    }
}

/** A level meter at [y], [height] tall: 64 cells, each a bar half its width, lit up to [lit]. */
private fun DrawScope.meter(y: Float, height: Float, lit: Int) {
    val cell = size.width / 64f
    for (i in 0 until 64) {
        val rgb = meterColour(i.toUInt()).toInt()
        val colour = Color(0xFF000000.toInt() or rgb).copy(alpha = if (i < lit) 1f else 0.2f)
        drawRoundRect(colour, Offset(cell * i + cell / 4f, y), Size(cell / 2f, height), CornerRadius(cell * 0.25f))
    }
}

/** A sound row's cell at ([x], [y]), [w] by [h] pixels: its colour and its waveform's bars, one a point, over its height less 2-point margins. */
fun DrawScope.soundCell(s: Session, id: ULong, x: Float, y: Float, w: Float, h: Float, alpha: Float = 1f) {
    if (x > size.width || x + w < 0f) return
    val u = density
    val t = Look.theme
    drawRoundRect(rgb(t.soundCell), Offset(x, y), Size(w, h), CornerRadius(Look.sizes.cellRadius * u), alpha = alpha)
    // (the bars on the screen alone: a long sound's cell is many screens wide)
    val first = maxOf(0, kotlin.math.floor(-x / u).toInt())
    val bars = s.cellWavePart(id, (w / u).toUInt().coerceAtLeast(1u), first.toUInt(), (size.width / u).toUInt() + 2u)
    val tall = h - 4 * u
    val colour = rgb(t.soundWave)
    for ((k, b) in bars.withIndex()) {
        val bx = x + (first + k) * u
        if (b <= 0f || bx < 0f || bx > size.width) continue
        val bh = maxOf(b * tall, u)
        drawRect(colour, Offset(bx, y + (h - bh) / 2f), Size(u, bh), alpha = alpha)
    }
}
