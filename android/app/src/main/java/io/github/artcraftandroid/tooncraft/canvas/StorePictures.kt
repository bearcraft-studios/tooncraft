package io.github.artcraftandroid.tooncraft.canvas

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Where a picture of the plugin store shows, and the most pixels along a side it is read at for that: a card, a plugin's page, the whole window. */
enum class StorePictureSize(val side: Int) { CARD(480), PAGE(1600), WINDOW(3072) }

/** A picture of the plugin store: still on its way, here, or not to be had. */
sealed interface StorePicture {
    data object Coming : StorePicture
    data class Here(val image: ImageBitmap) : StorePicture
    data object Missing : StorePicture
}

/**
 * The pictures on the plugin store's cards and pages (docs/plugin-store.md), read one after the other
 * on [io] once they are to show ([want]), so the words are there first. [read] is the core's: the
 * picture at an address checked, from its copy kept or the network. A page's go as it is left
 * ([leavePage]). Everything else here is the main thread's.
 */
class StorePictures(
    private val scope: CoroutineScope,
    private val io: CoroutineDispatcher,
    private val read: (String) -> ByteArray?,
    private val decode: (ByteArray, Int) -> ImageBitmap? = ::storePicture,
) {
    private data class Key(val address: String, val size: StorePictureSize)

    private val pictures = mutableStateMapOf<Key, StorePicture>()
    private val wanted = ArrayDeque<Key>()
    private var reading: Key? = null
    private var pages = 0

    /** The picture shown over the window, by its address; none if none is. */
    var opened by mutableStateOf<String?>(null)
        private set

    fun at(address: String, size: StorePictureSize): StorePicture = pictures[Key(address, size)] ?: StorePicture.Coming

    /** The picture at [address] is to show at [size]: read if it isn't here, after those already asked for. */
    fun want(address: String, size: StorePictureSize) {
        val key = Key(address, size)
        if (key in pictures || key in wanted || key == reading) return
        // the one opened before the rest of its page
        if (size == StorePictureSize.WINDOW) wanted.addFirst(key) else wanted.addLast(key)
        if (reading == null) next()
    }

    private fun next() {
        val key = wanted.removeFirstOrNull() ?: return
        reading = key
        val page = pages
        scope.launch {
            val image = withContext(io) { runCatching { read(key.address)?.let { decode(it, key.size.side) } }.getOrNull() }
            reading = null
            if (key.size == StorePictureSize.CARD || page == pages) pictures[key] = image?.let(StorePicture::Here) ?: StorePicture.Missing
            next()
        }
    }

    /** The picture at [address] shown over the window. */
    fun open(address: String) {
        opened = address
        want(address, StorePictureSize.WINDOW)
    }

    fun close() {
        opened = null
        drop { it.size == StorePictureSize.WINDOW }
    }

    /** A plugin's page left: its pictures go. */
    fun leavePage() {
        pages++
        opened = null
        drop { it.size != StorePictureSize.CARD }
    }

    /** Browse opened again: cards whose picture couldn't be had ask for it again. */
    fun askAgain() = drop { pictures[it] == StorePicture.Missing }

    private fun drop(which: (Key) -> Boolean) {
        wanted.removeAll(which)
        pictures.keys.filter(which).forEach(pictures::remove)
    }
}

/** How much smaller, by halves, a picture of [width] by [height] pixels is read so its longer side is still at least [side]. */
internal fun storeSample(width: Int, height: Int, side: Int): Int {
    var sample = 1
    while (maxOf(width, height) / (sample * 2) >= side) sample *= 2
    return sample
}

/** The picture in [bytes] (a PNG, JPEG or WebP the core checked), its longer side at most [side] pixels; null if it doesn't read. */
internal fun storePicture(bytes: ByteArray, side: Int): ImageBitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    // (what the core read of its size and what it decodes to are the same file's; held to it all the same)
    if (bounds.outWidth !in 1..4096 || bounds.outHeight !in 1..4096) return null
    val options = BitmapFactory.Options().apply {
        inSampleSize = storeSample(bounds.outWidth, bounds.outHeight, side)
        inPreferredConfig = Bitmap.Config.ARGB_8888
    }
    val read = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: return null
    val longer = maxOf(read.width, read.height)
    if (longer <= side) return read.asImageBitmap()
    val small = Bitmap.createScaledBitmap(read, (read.width * side / longer).coerceAtLeast(1), (read.height * side / longer).coerceAtLeast(1), true)
    if (small !== read) read.recycle()
    return small.asImageBitmap()
}
