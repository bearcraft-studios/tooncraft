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
 * comes and goes.
 */
@Composable
fun CanvasCoverOverlay(s: Session, vm: CanvasViewModel) {
    var cover by remember { mutableStateOf(s.canvasCover()) }
    LaunchedEffect(vm.canvasWindows) {
        cover = s.canvasCover() ?: return@LaunchedEffect
        while (true) {
            withFrameNanos { }
            // (following the view while it waits: the bars' room, a turned screen)
            cover = s.canvasCover() ?: break
        }
        withFrameNanos { }
        cover = null
    }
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
