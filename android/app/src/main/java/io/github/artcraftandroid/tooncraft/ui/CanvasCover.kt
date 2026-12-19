package io.github.artcraftandroid.tooncraft.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Path
import io.github.artcraftandroid.tooncraft.canvas.CanvasViewModel
import io.github.artcraftandroid.tooncraft.core.Session

/**
 * The canvas's window shows black until its first frame, which waits on the GPU's start (seconds on
 * a slow tablet as a project opens or is made): the surround and the page, as that frame lays them,
 * cover it until the core says the window has shown a frame of its own, and one frame more (so that
 * frame reaches the screen first). Looked at each frame only while it covers, again as each window
 * comes and goes (see [followCover]).
 */
@Composable
fun CanvasCoverOverlay(s: Session, vm: CanvasViewModel) {
    var cover by remember { mutableStateOf(s.canvasCover()) }
    LaunchedEffect(vm.canvasWindows) { followCover({ s.canvasCover() }) { cover = it } }
    val c = cover ?: return
    Canvas(Modifier.fillMaxSize()) {
        drawRect(rgb(c.surround))
        val paper = c.paper ?: return@Canvas
        if (c.paperEverywhere) {
            drawRect(rgb(paper))
            return@Canvas
        }
        val p = c.page
        if (p.size < 8) return@Canvas
        val page = Path().apply {
            moveTo(p[0], p[1])
            lineTo(p[2], p[3])
            lineTo(p[4], p[5])
            lineTo(p[6], p[7])
            close()
        }
        drawPath(page, rgb(paper))
    }
}

/**
 * Shows the cover [look] says is due through [show], looking again each frame (following the view
 * while it waits: the bars' room, a turned screen), until none is due; then, one frame more (so the
 * window's own frame reaches the screen first), none. A window that showed its first frame before
 * the first look (the GPU device kept from the window before draws at once, while the editor's
 * first frames are slow, as with its timeline expanded) has its cover taken off all the same: left
 * as it was, the page covered the canvas for good, every layer hidden.
 */
internal suspend fun <T : Any> followCover(look: () -> T?, show: (T?) -> Unit) {
    while (true) {
        show(look() ?: break)
        withFrameNanos { }
    }
    withFrameNanos { }
    show(null)
}
