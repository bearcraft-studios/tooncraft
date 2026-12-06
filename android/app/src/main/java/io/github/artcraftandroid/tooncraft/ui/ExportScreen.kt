package io.github.artcraftandroid.tooncraft.ui

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Bitmap
import android.content.ContentResolver
import android.content.ContentValues
import android.os.Build
import android.provider.MediaStore
import androidx.annotation.RequiresApi
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.drag
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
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
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.SaveChoice
import io.github.artcraftandroid.tooncraft.core.SaveTarget
import io.github.artcraftandroid.tooncraft.core.exportGalleryFolder
import io.github.artcraftandroid.tooncraft.core.exportSaveChoices
import io.github.artcraftandroid.tooncraft.core.ExportBox
import io.github.artcraftandroid.tooncraft.core.ExportCard
import io.github.artcraftandroid.tooncraft.core.ExportControl
import io.github.artcraftandroid.tooncraft.core.ExportException
import io.github.artcraftandroid.tooncraft.core.ExportItem
import io.github.artcraftandroid.tooncraft.core.ExportJobKind
import io.github.artcraftandroid.tooncraft.core.ExportResult
import io.github.artcraftandroid.tooncraft.core.ExportRowKind
import io.github.artcraftandroid.tooncraft.core.Icon
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.exportCheckCopied
import io.github.artcraftandroid.tooncraft.core.exportErrorText
import io.github.artcraftandroid.tooncraft.core.exportFailureText
import io.github.artcraftandroid.tooncraft.core.exportSpaceShort
import io.github.artcraftandroid.tooncraft.core.exportLayout
import io.github.artcraftandroid.tooncraft.core.exportOverlay
import io.github.artcraftandroid.tooncraft.core.exportSizes
import io.github.artcraftandroid.tooncraft.core.exportTabs
import io.github.artcraftandroid.tooncraft.core.zipFolder
import io.github.artcraftandroid.tooncraft.export.VideoEncoder
import java.io.File
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/** The page's colours, the theme's; its places, measured on the reference. */
private object ExportLook {
    private val t get() = Look.theme
    val label get() = rgb(t.settingsLabel)
    val card get() = rgb(t.settingsCard)
    val track get() = rgb(t.settingsTrack)
    val toggleOff get() = rgb(t.toggleOff)
    val segmentTrack get() = rgb(t.segmentTrack)
    val segmentChip get() = rgb(t.segmentSelected)
    val value get() = rgb(t.value)
    val boxFill get() = rgb(t.search)
    val boxEdge get() = rgb(t.boxEdge)
    val boxLabel get() = rgb(t.boxLabel)
    val button get() = rgb(t.search)
    val buttonText get() = rgb(t.buttonText)
    val cancel get() = rgb(t.search)
    val export get() = rgb(t.chosen)
    val back get() = rgb(t.secondaryLabel)
    val pickerSelected get() = rgb(t.accent3)
    val previewTrack get() = rgb(t.settingsTrack)
    val progressTrack get() = rgb(t.progressTrack)
    val text get() = rgb(t.text)
    val thumb get() = rgb(t.thumb)
    const val INSET = 11.25f
    const val LIST_BACK_Y = 26f
    const val LIST_TOP = 50f
    const val DISABLED = 0.3f
    const val THUMB = 6f
    const val TAG = "ToonCraft"
    const val CHOSEN = "io.github.artcraftandroid.tooncraft.EXPORT_CHOSEN"
}

@Composable
private fun T(text: String, size: Float, colour: Color, weight: FontWeight = FontWeight.Normal, align: TextAlign = TextAlign.Start, lines: Int = 1, modifier: Modifier = Modifier) {
    Text(text, modifier, color = colour, fontSize = units(size), fontFamily = Look.family, fontWeight = weight, textAlign = align, maxLines = lines)
}

private val quiet = MutableInteractionSource()

private fun Modifier.tap(onTap: () -> Unit): Modifier = clickable(interactionSource = quiet, indication = null, onClick = onTap)

private fun Color.faded(on: Boolean): Color = if (on) this else copy(alpha = alpha * ExportLook.DISABLED)

private fun pictureOf(width: Int, height: Int, pixels: ByteArray): ImageBitmap {
    val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
    bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(pixels))
    return bitmap.asImageBitmap()
}

/** A job under way: its progress, and whether it was called off. */
private class Job(val steps: Int) {
    @Volatile var cancelled = false
}

/**
 * The Export page: the title bar, the types' tabs on the left when the screen is wide, the
 * column of cards (or a choice row's pushed list), the preview with its frame slider, Cancel and
 * Export; the progress overlay while a job runs; then the share sheet, and an alert (Save or
 * Discard) when what was made went nowhere. What each row shows and does is the core's.
 */
@Composable
fun ExportScreen(s: Session, vm: CanvasViewModel, w: Float, h: Float, onClose: () -> Unit) {
    val t = Look.theme
    val k = ExportLook
    val context = LocalContext.current
    val sizes = remember { exportSizes() }
    var picker by remember { mutableStateOf<ExportControl?>(null) }
    var job by remember { mutableStateOf<Job?>(null) }
    // a job called off whose thread hasn't ended yet (the next waits for it)
    var stopping by remember { mutableStateOf<Job?>(null) }
    // what was made being copied where the user picked
    var saving by remember { mutableStateOf(false) }
    var done by remember { mutableFloatStateOf(0f) }
    var made by remember { mutableStateOf<ExportResult?>(null) }
    var alert by remember { mutableStateOf<Triple<String, String, List<Pair<String, Boolean>>>?>(null) }
    // the unsaved alert's buttons, as the core gives them (none for other alerts)
    var choices by remember { mutableStateOf<List<SaveChoice>>(emptyList()) }
    /** The alert when what was made went nowhere: its buttons save it to the gallery or a folder, or let it go. */
    fun unsaved() {
        val result = made ?: return
        val o = exportOverlay()
        choices = exportSaveChoices(result, Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q)
        alert = Triple(o.unsavedTitle, o.unsavedMessage, choices.map { it.label to it.destructive })
    }
    var sharing by remember { mutableStateOf(false) }
    var chosen by remember { mutableStateOf(false) }
    val version = vm.version
    // the wide layout's file types (MP4 | MOV, the picture formats) in a column of their own
    val fileTypes = remember(version) { s.exportFileTypes() }
    val layout = remember(version, w, h) { exportLayout(w, h, s.exportAspect(), fileTypes != null) }
    val page = remember(version, layout.compact) { s.exportPage(layout.compact) }

    // Cancel: the sheet goes at once, and the job's thread stops at its next look
    fun cancel() {
        val running = job ?: return
        running.cancelled = true
        s.exportCancel()
        stopping = running
        job = null
    }

    BackHandler {
        s.noteBack("Back")
        when {
            job != null -> cancel()
            saving -> Unit
            picker != null -> picker = null
            alert == null -> {
                s.exportClose()
                onClose()
            }
        }
    }

    // a share chosen: the chooser says so through this
    DisposableEffect(Unit) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(c: Context?, intent: Intent?) {
                chosen = true
            }
        }
        val filter = IntentFilter(k.CHOSEN)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            context.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            @Suppress("UnspecifiedRegisterReceiverFlag")
            context.registerReceiver(receiver, filter)
        }
        onDispose { context.unregisterReceiver(receiver) }
    }
    // back from the share sheet without a target: the alert
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    DisposableEffect(lifecycle) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME && sharing) {
                sharing = false
                if (!chosen) {
                    unsaved()
                } else {
                    made = null
                }
            }
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }
    val saver = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("*/*")) { uri ->
        val file = made?.let { shareFile(it) }
        if (uri != null && file != null) {
            // copied off the app's thread (a long movie takes a while); one that fails leaves no half-written file
            saving = true
            val resolver = context.contentResolver
            Thread {
                val failed = runCatching {
                    val out = resolver.openOutputStream(uri, "wt") ?: error("the place picked can't be written")
                    out.use { o -> file.inputStream().use { exportCheckCopied(file.length().toULong(), it.copyTo(o).toULong()) } }
                }.exceptionOrNull()
                if (failed != null) runCatching { android.provider.DocumentsContract.deleteDocument(resolver, uri) }
                vm.post {
                    saving = false
                    if (failed == null) {
                        made = null
                    } else {
                        io.github.artcraftandroid.tooncraft.RunLog.failed("saving the export", failed)
                        alert = Triple("Export", failureText(failed, context.cacheDir.usableSpace), listOf("OK" to false))
                    }
                }
            }.start()
        } else if (made != null) {
            unsaved()
        }
    }

    /** What was made, into the device's pictures or movies (copied off the app's thread). */
    fun toGallery(result: ExportResult) {
        val file = shareFile(result) ?: return
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return
        saving = true
        val resolver = context.contentResolver
        Thread {
            val failed = runCatching {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) saveToGallery(resolver, file, result)
            }.exceptionOrNull()
            vm.post {
                saving = false
                if (failed == null) {
                    made = null
                } else {
                    io.github.artcraftandroid.tooncraft.RunLog.failed("saving the export to the gallery", failed)
                    alert = Triple("Export", failureText(failed, context.cacheDir.usableSpace), listOf("OK" to false))
                }
            }
        }.start()
    }

    fun share(result: ExportResult) {
        val file = shareFile(result) ?: return
        val uri = FileProvider.getUriForFile(context, context.packageName + ".files", file)
        val send = Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_STREAM, uri)
        send.type = if (result.folder) "application/zip" else result.mime
        send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        val back = PendingIntent.getBroadcast(
            context,
            0,
            Intent(k.CHOSEN).setPackage(context.packageName),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
        )
        chosen = false
        sharing = true
        context.startActivity(io.github.artcraftandroid.tooncraft.canvas.ShareSheet.of(context, send, back.intentSender))
    }

    fun start() {
        val folder = File(context.cacheDir, "export").apply {
            deleteRecursively()
            mkdirs()
        }
        val info = try {
            s.exportStart(folder.absolutePath)
        } catch (e: ExportException) {
            alert = Triple("Export", exportErrorText(e), listOf("OK" to false))
            return
        }
        // one that won't fit in the free space is told before it starts, not after minutes of work
        val short = exportSpaceShort(info, folder.usableSpace.toULong())
        if (short != null) {
            s.exportCancel()
            alert = Triple("Export", short, listOf("OK" to false))
            return
        }
        val running = Job(info.steps.toInt())
        job = running
        done = 0f
        Thread {
            val outcome: Result<ExportResult> = runCatching {
                if (info.kind == ExportJobKind.VIDEO) {
                    VideoEncoder(s, info).run(progress = { done = it.toFloat() / running.steps.coerceAtLeast(1) }, cancelled = { running.cancelled })
                } else {
                    while (!running.cancelled) {
                        val p = s.exportStep()
                        done = p.done.toFloat() / p.steps.toFloat().coerceAtLeast(1f)
                        if (p.done >= p.steps) break
                    }
                }
                // a movie's sound (whether the system's encoder or the core made its pictures),
                // through the system's AAC encoder
                if (info.audio && !running.cancelled) {
                    io.github.artcraftandroid.tooncraft.audio.SoundServices.encodeMovieSound(s) { running.cancelled }
                }
                if (running.cancelled) throw ExportException.Cancelled()
                val result = s.exportFinish()
                if (result.folder) zipFolder(result.path, result.path + ".zip")
                result
            }
            vm.post {
                if (stopping === running) stopping = null
                // called off: the sheet went already, and nothing is shared or told
                if (running.cancelled) {
                    s.exportCancel()
                    return@post
                }
                job = null
                outcome.onSuccess { result ->
                    made = result
                    share(result)
                }.onFailure { e ->
                    s.exportCancel()
                    if (e !is ExportException.Cancelled) {
                        io.github.artcraftandroid.tooncraft.RunLog.failed("exporting", e)
                        val text = failureText(e, folder.usableSpace)
                        io.github.artcraftandroid.tooncraft.core.logLine(io.github.artcraftandroid.tooncraft.core.LogLevel.ERROR, "export", "failed: $text")
                        alert = Triple("Export", text, listOf("OK" to false))
                    }
                }
            }
        }.start()
    }

    Box(Modifier.fillMaxSize().background(rgb(t.background3)).blockTouches())
    Box(Modifier.size(w.dp, sizes.bar.dp).background(rgb(t.background2)))
    Box(Modifier.offset(30.dp, (44.5f - 22f).dp).size(300.dp, 44.dp), contentAlignment = Alignment.CenterStart) {
        T("Export", 35f, rgb(t.foreground), FontWeight.SemiBold)
    }
    if (!layout.compact) {
        val current = remember(version) { s.exportTab() }
        exportTabs().forEachIndexed { i, info ->
            val y = sizes.bar + 11f + i * sizes.tabRow
            val on = info.tab == current
            // the chosen type on the accent
            Box(
                Modifier.offset(12.dp, y.dp).size((sizes.tabsW - 24f).dp, sizes.tabRow.dp)
                    .background(if (on) rgb(t.accent2) else Color.Transparent, RoundedCornerShape(8.dp))
                    .tap {
                        if (!on) {
                            s.setExportTab(info.tab)
                            picker = null
                            vm.changed()
                        }
                    },
            )
            val colour = if (on) rgb(t.foreground) else rgb(t.foreground).copy(alpha = 0.5f)
            At(12f + 25f - 20f, y + sizes.tabRow / 2f - 20f, 40f, 40f) {
                Canvas(Modifier.fillMaxSize()) { drawIcon(info.icon, colour, if (on) rgb(t.accent2) else rgb(t.background3)) }
            }
            Box(Modifier.offset((12f + 55f).dp, y.dp).size(170.dp, sizes.tabRow.dp), contentAlignment = Alignment.CenterStart) {
                T(info.label, 19f, colour, FontWeight.Bold)
            }
        }
        // the tab's file types: a chip each, the chosen one on the accent
        if (fileTypes != null && layout.typesW > 0f) {
            val row = sizes.typeRow
            val inset = sizes.typeChipInset
            fileTypes.items.forEachIndexed { i, label ->
                val on = fileTypes.chosen?.toInt() == i
                val y = layout.typesTop + i * row
                Box(
                    Modifier.offset(layout.typesX.dp, (y + inset).dp).size(layout.typesW.dp, (row - 2f * inset).dp)
                        .background(if (on) rgb(t.accent2) else Color.Transparent, RoundedCornerShape(8.dp))
                        .tap {
                            if (!on) {
                                s.exportChoose(io.github.artcraftandroid.tooncraft.core.ExportControl.FILE_TYPE, i.toUInt())
                                vm.changed()
                            }
                        }
                        .padding(start = sizes.typeTextX.dp),
                    contentAlignment = Alignment.CenterStart,
                ) { T(label, sizes.typeText, if (on) rgb(t.foreground) else rgb(t.foreground).copy(alpha = 0.5f)) }
            }
        }
    }
    val shown = picker
    if (shown != null) {
        ChoiceList(s, vm, shown, layout.columnX - 1f, sizes.bar, layout.columnW + 8.5f) { picker = null }
    } else {
        val scroll = rememberScrollState()
        Box(Modifier.offset(layout.columnX.dp, layout.top.dp).size(layout.columnW.dp, (h - layout.top).coerceAtLeast(0f).dp)) {
            Column(Modifier.fillMaxSize().verticalScroll(scroll)) {
                page.cards.forEachIndexed { n, card ->
                    if (n > 0) Box(Modifier.height(sizes.cardGap.dp))
                    Card(s, vm, card) { picker = it }
                }
                Box(Modifier.height(80.dp))
            }
        }
    }
    Preview(s, vm, layout)
    // Cancel and Export
    At(layout.cancelX, layout.buttonsY, layout.cancelW, 44f) {
        Box(Modifier.fillMaxSize().background(k.cancel, RoundedCornerShape(10.dp)).tap {
            if (job == null && alert == null) {
                s.exportClose()
                onClose()
            }
        }, contentAlignment = Alignment.Center) { T("Cancel", 18f, rgb(t.foreground)) }
    }
    At(layout.exportX, layout.buttonsY, layout.exportW, 44f) {
        Box(Modifier.fillMaxSize().background(k.export.faded(page.canExport), RoundedCornerShape(10.dp)).tap {
            if (job == null && stopping == null && !saving && alert == null && page.canExport) start()
        }, contentAlignment = Alignment.Center) { T("Export", 18f, Color.White.faded(page.canExport)) }
    }
    val running = job
    if (running != null) ProgressOverlay(w, h, remember { exportOverlay() }.title, done) { cancel() }
    if (saving) ProgressOverlay(w, h, remember { exportOverlay() }.title, null, null)
    val shownAlert = alert
    if (shownAlert != null) {
        Alert(w, h, shownAlert.first, shownAlert.second, shownAlert.third) { i ->
            alert = null
            val result = made
            val choice = choices.getOrNull(i)
            choices = emptyList()
            when {
                result == null || choice == null -> made = null
                choice.target == SaveTarget.GALLERY -> toGallery(result)
                choice.target == SaveTarget.FOLDER -> saver.launch(shareFile(result)?.name ?: result.fileName)
                else -> made = null
            }
        }
    }
}

/**
 * [file] (what [result] made) into the device's pictures or movies, in the core's folder there: the
 * entry is made pending, filled, then shown; one that fails is taken away again.
 */
@RequiresApi(Build.VERSION_CODES.Q)
private fun saveToGallery(resolver: ContentResolver, file: File, result: ExportResult) {
    val video = result.mime.startsWith("video/")
    val place = if (video) {
        MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    } else {
        MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
    }
    val values = ContentValues().apply {
        put(MediaStore.MediaColumns.DISPLAY_NAME, file.name)
        put(MediaStore.MediaColumns.MIME_TYPE, result.mime)
        put(MediaStore.MediaColumns.RELATIVE_PATH, exportGalleryFolder(result))
        put(MediaStore.MediaColumns.IS_PENDING, 1)
    }
    val uri = resolver.insert(place, values) ?: error("the gallery didn't take it")
    try {
        val out = resolver.openOutputStream(uri, "w") ?: error("the gallery can't be written")
        out.use { o -> file.inputStream().use { exportCheckCopied(file.length().toULong(), it.copyTo(o).toULong()) } }
        resolver.update(uri, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
    } catch (e: Exception) {
        resolver.delete(uri, null, null)
        throw e
    }
}

/** A failed export or save in words: the core's, with the free space ([free] bytes) when it is short. */
private fun failureText(e: Throwable, free: Long): String =
    if (e is ExportException) exportFailureText(e, free.toULong())
    else (e.message ?: "The export stopped on an error the system gave no reason for (${e.javaClass.simpleName}).")

/** The file to hand out for what was made: a sequence's folder as its zip. */
private fun shareFile(result: ExportResult): File? {
    val f = if (result.folder) File(result.path + ".zip") else File(result.path)
    return f.takeIf { it.exists() }
}

/**
 * The progress sheet while a job runs: [title], the bar filled to [fraction] (none: no bar, the title
 * in the middle), and Cancel when there is [onCancel].
 */
@Composable
fun ProgressOverlay(w: Float, h: Float, title: String, fraction: Float?, onCancel: (() -> Unit)?) {
    val t = Look.theme
    val o = remember { exportOverlay() }
    Box(Modifier.fillMaxSize().background(rgb(t.background2)).blockTouches())
    val mid = h / 2f
    val above = if (fraction != null) o.titleAbove else 0f
    Box(Modifier.offset(0.dp, (mid - above - 25f).dp).size(w.dp, 50.dp), contentAlignment = Alignment.Center) {
        T(title, 40f, rgb(t.foreground), FontWeight.Bold)
    }
    if (fraction != null) {
        Canvas(Modifier.offset(o.barInset.dp, (mid - o.barHeight / 2f).dp).size((w - 2f * o.barInset).dp, o.barHeight.dp)) {
            drawRoundRect(ExportLook.progressTrack, cornerRadius = CornerRadius(2f * density))
            drawRoundRect(rgb(t.accent1), size = Size(size.width * fraction.coerceIn(0f, 1f), size.height), cornerRadius = CornerRadius(2f * density))
        }
    }
    if (onCancel == null) return
    val colour = rgb(t.foreground).copy(alpha = 0.4f)
    At(w / 2f - o.cancelW / 2f, mid + o.cancelBelow - o.cancelH / 2f, o.cancelW, o.cancelH) {
        Row(
            Modifier.fillMaxSize().background(rgb(t.foreground).copy(alpha = 0.1f), RoundedCornerShape(o.cancelRadius.dp)).tap(onCancel),
            horizontalArrangement = Arrangement.Center,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Canvas(Modifier.size(30.dp)) { drawIcon(Icon.CROSS, colour, rgb(t.background2)) }
            T(o.cancel, 25f, colour, FontWeight.Bold)
        }
    }
}

/** One card: its title and rows. */
@Composable
private fun Card(s: Session, vm: CanvasViewModel, card: ExportCard, onPicker: (ExportControl) -> Unit) {
    val k = ExportLook
    val sizes = remember { exportSizes() }
    Column(Modifier.fillMaxWidth().height(card.height.dp).background(k.card, RoundedCornerShape(10.dp))) {
        Box(Modifier.fillMaxWidth().height(card.top.dp)) {
            val title = card.title
            if (title != null) {
                Box(Modifier.offset(k.INSET.dp, (sizes.titleY - 12f).dp).height(24.dp), contentAlignment = Alignment.CenterStart) {
                    T(title, 16f, k.label, FontWeight.SemiBold)
                }
            }
        }
        card.rows.forEach { row -> RowView(s, vm, row, onPicker) }
    }
}

@Composable
private fun RowLabel(text: String, on: Boolean, lines: Int = 1) = T(text, 14f, ExportLook.label.faded(on), FontWeight.Medium, lines = lines)

/** One row of a card. */
@Composable
private fun RowView(s: Session, vm: CanvasViewModel, row: ExportItem, onPicker: (ExportControl) -> Unit) {
    val t = Look.theme
    val k = ExportLook
    val inset = k.INSET
    val on = row.enabled
    val rowModifier = Modifier.fillMaxWidth().height(row.height.dp)
    val control by rememberUpdatedState(row.control)
    when (val kind = row.kind) {
        is ExportRowKind.Choice -> Row(
            rowModifier.tap { if (on) onPicker(row.control) }.padding(start = inset.dp, end = (inset - 5.75f).dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.weight(1f)) { RowLabel(row.label, on) }
            T(kind.value, 16.1f, rgb(t.foreground).faded(on))
            Canvas(Modifier.size(25.dp)) { drawIcon(Icon.CHEVRON, rgb(t.foreground).faded(on), k.card) }
        }
        is ExportRowKind.Toggle -> Row(
            rowModifier.tap {
                if (on) {
                    s.exportToggle(row.control, !kind.on)
                    vm.changed()
                }
            }.padding(horizontal = inset.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.weight(1f).padding(end = 12.dp)) { RowLabel(row.label, on, lines = 2) }
            Canvas(Modifier.size(51.dp, 31.dp)) {
                drawRoundRect((if (kind.on) rgb(t.accent1) else k.toggleOff).faded(on), cornerRadius = CornerRadius(size.height / 2))
                val x = if (kind.on) size.width - size.height / 2 else size.height / 2
                drawCircle(Color.White.faded(on), 13.5f * density, Offset(x, size.height / 2))
            }
        }
        is ExportRowKind.Slider -> {
            var dragging by remember { mutableStateOf(false) }
            Box(rowModifier) {
                Box(Modifier.fillMaxWidth().height(46.dp).padding(horizontal = inset.dp), contentAlignment = Alignment.CenterStart) {
                    if (kind.title) T(row.label, 16f, k.label.faded(on), FontWeight.SemiBold) else RowLabel(row.label, on)
                }
                Box(Modifier.fillMaxWidth().height(42.5f.dp).padding(horizontal = inset.dp), contentAlignment = Alignment.CenterEnd) {
                    T(kind.text, 14f, k.label.faded(on))
                }
                Canvas(
                    Modifier.fillMaxSize().pointerInput(on) {
                        if (!on) return@pointerInput
                        val x0 = (inset + k.THUMB) * density
                        fun at(x: Float) = ((x - x0) / (size.width - 2 * x0).coerceAtLeast(1f)).coerceIn(0f, 1f)
                        awaitEachGesture {
                            val down = awaitFirstDown()
                            dragging = true
                            s.exportSlider(control, at(down.position.x))
                            vm.changed()
                            drag(down.id) {
                                s.exportSlider(control, at(it.position.x))
                                vm.changed()
                                it.consume()
                            }
                            dragging = false
                        }
                    },
                ) {
                    val u = density
                    val x0 = inset * u
                    val x1 = size.width - inset * u
                    val y = 43.5f * u
                    val x = x0 + k.THUMB * u + (x1 - x0 - 2 * k.THUMB * u) * kind.position.coerceIn(0f, 1f)
                    drawRoundRect(k.track.faded(on), Offset(x0, y - 2 * u), Size(x1 - x0, 4 * u), CornerRadius(2 * u))
                    drawRoundRect(rgb(t.sliderFill).faded(on), Offset(x0, y - 2 * u), Size(x - x0, 4 * u), CornerRadius(2 * u))
                    drawCircle(k.thumb.faded(on), (if (dragging) 15f else k.THUMB) * u, Offset(x, y))
                }
            }
        }
        is ExportRowKind.Segments -> Column(rowModifier.padding(horizontal = inset.dp), verticalArrangement = if (kind.labelled) Arrangement.Top else Arrangement.Center) {
            if (kind.labelled) {
                Box(Modifier.height(36.25f.dp).padding(bottom = 3f.dp), contentAlignment = Alignment.CenterStart) { RowLabel(row.label, on) }
            }
            Row(Modifier.fillMaxWidth().height(32.dp).background(k.segmentTrack, RoundedCornerShape(8.dp)).padding(2.dp)) {
                kind.labels.forEachIndexed { i, label ->
                    val chosen = i.toUInt() == kind.chosen
                    Box(
                        Modifier.weight(1f).fillMaxHeight().background(if (chosen) k.segmentChip else Color.Transparent, RoundedCornerShape(6.dp))
                            .tap {
                                s.exportSegment(row.control, i.toUInt())
                                vm.changed()
                            },
                        contentAlignment = Alignment.Center,
                    ) { T(label, 13.3f, k.text) }
                }
            }
        }
        is ExportRowKind.Name -> NameRow(s, vm, row.control, kind.text, rowModifier)
        is ExportRowKind.Boxes -> Row(rowModifier.padding(horizontal = inset.dp), verticalAlignment = Alignment.CenterVertically) {
            val sizes = remember { exportSizes() }
            kind.boxes.forEachIndexed { i, b ->
                if (i > 0) Box(Modifier.width(sizes.boxGap.dp))
                BoxField(s, vm, b, Modifier.weight(1f).height(sizes.boxHeight.dp))
            }
        }
        is ExportRowKind.Value -> Row(rowModifier.padding(horizontal = inset.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) { RowLabel(row.label, on) }
            T(kind.text, 14f, k.value)
        }
        is ExportRowKind.Field -> FieldRow(s, vm, row, kind.text, on, rowModifier)
        is ExportRowKind.Button -> Box(rowModifier.padding(start = inset.dp, end = inset.dp, top = 3.dp, bottom = 3.dp)) {
            Box(
                Modifier.fillMaxSize().background(k.button, RoundedCornerShape(8.dp)).clickable {
                    if (row.control == ExportControl.RESET) s.exportReset()
                    vm.changed()
                },
                contentAlignment = Alignment.Center,
            ) { T(row.label, 16f, k.buttonText) }
        }
    }
}

/** The name, large, typed into in place. */
@Composable
private fun NameRow(s: Session, vm: CanvasViewModel, control: ExportControl, text: String, modifier: Modifier) {
    var editing by remember { mutableStateOf<String?>(null) }
    val focus = remember { FocusRequester() }
    fun commit() {
        val typed = editing ?: return
        editing = null
        s.exportText(control, typed)
        vm.changed()
    }
    Box(modifier.padding(horizontal = ExportLook.INSET.dp).tap { if (editing == null) editing = text }, contentAlignment = Alignment.CenterStart) {
        val typed = editing
        if (typed == null) {
            T(text, 20f, ExportLook.text)
        } else {
            EndCaretField(
                typed,
                onValueChange = { editing = it },
                modifier = Modifier.fillMaxWidth().focusRequester(focus).onFocusLeft { commit() },
                singleLine = true,
                textStyle = TextStyle(color = ExportLook.text, fontSize = units(20f), fontFamily = Look.family),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { commit() }),
            )
            LaunchedEffect(Unit) { focus.requestFocus() }
        }
    }
}

/** The label, and on the right a value typed into (a tap starts typing, Done or leaving it keeps it). */
@Composable
private fun FieldRow(s: Session, vm: CanvasViewModel, row: ExportItem, text: String, on: Boolean, modifier: Modifier) {
    var editing by remember { mutableStateOf<String?>(null) }
    val focus = remember { FocusRequester() }
    fun commit() {
        val typed = editing ?: return
        editing = null
        s.exportText(row.control, typed)
        vm.changed()
    }
    Row(
        modifier.padding(horizontal = ExportLook.INSET.dp).tap { if (on && editing == null) editing = text },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.weight(0.4f)) { RowLabel(row.label, on) }
        Box(Modifier.weight(0.6f), contentAlignment = Alignment.CenterEnd) {
            val typed = editing
            if (typed == null) {
                T(text, 14f, ExportLook.text)
            } else {
                EndCaretField(
                    typed,
                    onValueChange = { editing = it },
                    modifier = Modifier.fillMaxWidth().focusRequester(focus).onFocusLeft { commit() },
                    singleLine = true,
                    textStyle = TextStyle(color = ExportLook.text, fontSize = units(14f), fontFamily = Look.family, textAlign = TextAlign.End),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { commit() }),
                )
                LaunchedEffect(Unit) { focus.requestFocus() }
            }
        }
    }
}

/** A boxed field: its label inside on the left, its number on the right, typed into. */
@Composable
private fun BoxField(s: Session, vm: CanvasViewModel, b: ExportBox, modifier: Modifier) {
    val k = ExportLook
    var editing by remember { mutableStateOf<String?>(null) }
    val focus = remember { FocusRequester() }
    fun commit() {
        val typed = editing ?: return
        editing = null
        s.exportText(b.control, typed)
        vm.changed()
    }
    Row(
        modifier.background(k.boxFill, RoundedCornerShape(8.dp)).border(1.dp, k.boxEdge, RoundedCornerShape(8.dp))
            .tap { if (editing == null) editing = b.text }.padding(start = 6.25f.dp, end = 6.75f.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        T(b.label, 14f, k.boxLabel)
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
            val typed = editing
            if (typed == null) {
                T(b.text, 14f, k.text)
            } else {
                EndCaretField(
                    typed,
                    onValueChange = { editing = it },
                    modifier = Modifier.width(60.dp).focusRequester(focus).onFocusLeft { commit() },
                    singleLine = true,
                    textStyle = TextStyle(color = k.text, fontSize = units(14f), fontFamily = Look.family, textAlign = TextAlign.End),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(onDone = { commit() }),
                )
                LaunchedEffect(Unit) { focus.requestFocus() }
            }
        }
    }
}

/** A choice row's list pushed over the column: the way back, then its items. */
@Composable
private fun ChoiceList(s: Session, vm: CanvasViewModel, control: ExportControl, left: Float, top: Float, width: Float, onBack: () -> Unit) {
    val t = Look.theme
    val k = ExportLook
    val sizes = remember { exportSizes() }
    val choices = remember(vm.version, control) { s.exportChoices(control) }
    Row(Modifier.offset(left.dp, (top + k.LIST_BACK_Y - 22f).dp).size(140.dp, 44.dp).tap(onBack), verticalAlignment = Alignment.CenterVertically) {
        Canvas(Modifier.size(28.dp, 40.dp)) { drawIcon(Icon.BACK, k.back, rgb(t.background3)) }
        T(choices.back, 17f, k.back)
    }
    choices.items.forEachIndexed { i, item ->
        val y = top + k.LIST_TOP + i * (sizes.listRow + 1f)
        val on = choices.chosen == i.toUInt()
        val fill = if (on) k.pickerSelected else rgb(t.background3)
        Row(
            Modifier.offset(left.dp, y.dp).size(width.dp, sizes.listRow.dp).background(fill).clickable {
                s.exportChoose(control, i.toUInt())
                vm.changed()
                onBack()
            },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val icon = choices.icons.getOrNull(i)
            if (icon != null) {
                Box(Modifier.width(20.dp))
                Canvas(Modifier.size(36.dp)) { drawIcon(icon, k.text, fill) }
                Box(Modifier.width(10.dp))
            } else {
                Box(Modifier.width(16.dp))
            }
            T(item, 16f, k.text)
        }
        Box(Modifier.offset(left.dp, (y + sizes.listRow).dp).size(width.dp, 1.dp).background(rgb(t.background4)))
    }
}

/** The preview card: the frame over a checker, its label and number, the slider. */
@Composable
private fun Preview(s: Session, vm: CanvasViewModel, l: io.github.artcraftandroid.tooncraft.core.ExportLayout) {
    val k = ExportLook
    val version = vm.version
    Box(Modifier.offset(l.previewX.dp, l.top.dp).size(l.previewW.dp, l.previewH.dp).background(k.card, RoundedCornerShape(10.dp)))
    val density = LocalDensity.current.density
    val pw = (l.pictureW * density).toInt().coerceAtLeast(1)
    val ph = (l.pictureH * density).toInt().coerceAtLeast(1)
    val frame = remember(version) { s.exportPreviewFrame() }
    // the core draws the preview away from this thread: what it made last shows meanwhile, asked
    // again until it is the page's as it is
    var picture by remember { mutableStateOf<ImageBitmap?>(null) }
    var made by remember { mutableStateOf(0uL) }
    LaunchedEffect(version, pw, ph) {
        while (true) {
            val known = made
            val shown = withContext(Dispatchers.Default) { s.exportPreviewShown(pw.toUInt(), ph.toUInt(), known) }
            shown.picture?.let { p -> picture = pictureOf(p.width.toInt(), p.height.toInt(), p.pixels) }
            made = shown.number
            if (shown.current) break
            delay(40)
        }
    }
    Canvas(Modifier.offset(l.pictureX.dp, l.pictureY.dp).size(l.pictureW.dp, l.pictureH.dp)) {
        val cell = 8f * density
        drawRect(Color.White)
        var y = 0f
        var j = 0
        while (y < size.height) {
            var x = 0f
            var i = 0
            while (x < size.width) {
                if ((i + j) % 2 == 1) drawRect(rgb(0xE0E0E0u), Offset(x, y), Size(minOf(cell, size.width - x), minOf(cell, size.height - y)))
                x += cell
                i++
            }
            y += cell
            j++
        }
    }
    picture?.let { Image(it, null, Modifier.offset(l.pictureX.dp, l.pictureY.dp).size(l.pictureW.dp, l.pictureH.dp), contentScale = ContentScale.FillBounds) }
    val x0 = l.previewX + 18f
    val sw = l.previewW - 36f
    Box(Modifier.offset((x0 + 1f).dp, (l.frameLabelY - 12f).dp).size(sw.dp, 24.dp), contentAlignment = Alignment.CenterStart) {
        T("Frame", 14f, k.label)
    }
    Box(Modifier.offset(x0.dp, (l.frameLabelY - 14f).dp).size((sw - 1f).dp, 24.dp), contentAlignment = Alignment.CenterEnd) {
        T(frame.frame.toString(), 14f, k.label)
    }
    val frames = frame.frames.toInt().coerceAtLeast(1)
    val current by rememberUpdatedState(frames)
    Canvas(
        Modifier.offset(x0.dp, (l.frameSliderY - 15f).dp).size(sw.dp, 30.dp).pointerInput(Unit) {
            val t0 = ExportLook.THUMB * density
            fun at(x: Float): UInt {
                val f = ((x - t0) / (size.width - 2 * t0).coerceAtLeast(1f)).coerceIn(0f, 1f)
                return (1 + Math.round(f * (current - 1))).toUInt()
            }
            awaitEachGesture {
                val down = awaitFirstDown()
                s.setExportPreviewFrame(at(down.position.x))
                vm.changed()
                drag(down.id) {
                    s.setExportPreviewFrame(at(it.position.x))
                    vm.changed()
                    it.consume()
                }
            }
        },
    ) {
        val u = density
        val y = size.height / 2
        drawRoundRect(k.previewTrack, Offset(0f, y - 2 * u), Size(size.width, 4 * u), CornerRadius(2 * u))
        val pos = if (frames > 1) (frame.frame.toInt() - 1).toFloat() / (frames - 1) else 0f
        val x = k.THUMB * u + (size.width - 2 * k.THUMB * u) * pos
        drawCircle(k.thumb, k.THUMB * u, Offset(x, y))
    }
}
