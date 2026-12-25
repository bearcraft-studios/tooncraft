package io.github.artcraftandroid.tooncraft.ui

import android.graphics.Bitmap
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import io.github.artcraftandroid.tooncraft.core.PanelPictures
import io.github.artcraftandroid.tooncraft.core.PictureKey
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.Thumbnail
import java.nio.ByteBuffer
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay

/**
 * A panel's small pictures (the layers' thumbnails, the brush library's previews), made by the core
 * away from this thread: a row lacking its picture, or showing an older one, asks for it as it draws
 * and shows what it had (or its empty place) meanwhile. The [most] shown last are kept.
 */
internal class PanelThumbs(private val panel: PanelPictures, private val most: Int) {
    private class Kept(val version: ULong, val width: UInt, val image: ImageBitmap)

    /** By layer; a brush's by its version, so that brushes moved about the library keep theirs. */
    private val kept = object : LinkedHashMap<ULong, Kept>(64, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<ULong, Kept>) = size > most
    }

    /** Moves on as pictures come: what draws them reads it, so it draws again. */
    private var arrived by mutableIntStateOf(0)

    /** Those the rows drawn lack, top first, and word that there are some. */
    private val wanted = LinkedHashMap<PictureKey, ULong>()
    private val word = Channel<Unit>(Channel.CONFLATED)

    /** Layer [id]'s picture (a brush: its version), [width] wide: the one made at [version], or an older one while [key]'s is made. Read while drawing. */
    fun picture(id: ULong, key: PictureKey, version: ULong, width: UInt): ImageBitmap? {
        if (arrived < 0) return null
        val had = kept[id]
        if (had == null || had.version != version || had.width != width) {
            wanted[key] = version
            word.trySend(Unit)
        }
        return had?.image
    }

    /** Hands the core what the rows lack and keeps the pictures made, while the panel shows. */
    suspend fun run(s: Session) {
        while (true) {
            // the last row's first, as the latest asked for is made first
            for ((key, version) in wanted.entries.reversed()) s.wantPicture(key, version)
            wanted.clear()
            keep(s)
            if (s.panelPicturesPending(panel)) delay(16L) else word.receive()
        }
    }

    private fun keep(s: Session) {
        val made = s.takePanelPictures(panel)
        if (made.isEmpty()) return
        for (m in made) {
            val image = m.picture?.let(::bitmap) ?: continue
            when (val key = m.key) {
                is PictureKey.Layer -> kept[key.layer] = Kept(m.version, key.width, image)
                is PictureKey.BoundLayer -> kept[key.layer] = Kept(m.version, key.width, image)
                is PictureKey.Brush -> kept[m.version] = Kept(m.version, key.width, image)
                else -> {}
            }
        }
        arrived++
    }

    /** A picture from the core as a bitmap: its pixels are premultiplied RGBA, as a bitmap keeps them. */
    private fun bitmap(t: Thumbnail): ImageBitmap {
        val bitmap = Bitmap.createBitmap(t.width.toInt(), t.height.toInt(), Bitmap.Config.ARGB_8888)
        bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(t.pixels))
        return bitmap.asImageBitmap()
    }
}

/** How many layers' thumbnails a panel keeps. */
private const val KEPT_LAYERS = 300

/** The thumbnails of [panel]'s layers, coming as long as it shows. */
@Composable
internal fun rememberLayerThumbs(s: Session, panel: PanelPictures): PanelThumbs {
    val thumbs = remember(s) { PanelThumbs(panel, KEPT_LAYERS) }
    LaunchedEffect(thumbs) { thumbs.run(s) }
    return thumbs
}
