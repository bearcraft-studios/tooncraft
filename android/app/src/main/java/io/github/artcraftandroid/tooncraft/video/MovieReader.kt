package io.github.artcraftandroid.tooncraft.video

import android.media.Image
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaExtractor
import android.media.MediaFormat
import android.os.SystemClock
import io.github.artcraftandroid.tooncraft.core.PictureLayout
import io.github.artcraftandroid.tooncraft.core.PicturePlanes
import io.github.artcraftandroid.tooncraft.core.VideoColours
import io.github.artcraftandroid.tooncraft.core.VideoPicture
import java.nio.ByteBuffer

/** The movie is one [MovieReader] can't read as the system's retriever does (never tried again). */
internal class UnfitMovie(why: String) : Exception(why)

/**
 * A movie's pictures through one decoder held open, read on from the last one asked for (see
 * [MovieWalk]), as the planes the decoder has them in. Used from one thread at a time.
 *
 * @throws UnfitMovie for a movie whose pictures the system shows in ways of its own (HDR, 10-bit).
 */
internal class MovieReader(path: String) {
    private val pictures = CodecPictures(path)
    private val walk = MovieWalk(pictures)

    /** What the movie says of its colours (null where it doesn't). */
    val named: VideoColours? get() = pictures.named

    /** How its brightness and colour become red, green and blue. */
    var colours = named ?: VideoColours.BT601

    /** When it was last read ([SystemClock.uptimeMillis]). */
    var used = SystemClock.uptimeMillis()
        private set

    /** The picture showing nearest to [us]. */
    fun at(us: Long): VideoPicture? {
        val p = walk.at(us)
        used = SystemClock.uptimeMillis()
        val planes = (p?.layout as? PictureLayout.Planes)?.planes ?: return null
        return p.copy(layout = PictureLayout.Planes(planes.copy(colours = colours)))
    }

    fun release() {
        runCatching { walk.letGo() }
        pictures.release()
    }
}

/** The decoder behind [MovieReader]. */
private class CodecPictures(path: String) : MoviePictures<VideoPicture> {
    private val extractor = MediaExtractor()

    /** Where key pictures lie is looked up apart, so that reading goes on from where it is. */
    private val scout = MediaExtractor()
    private var codec: MediaCodec? = null
    private val info = MediaCodec.BufferInfo()
    private val turns: Int
    private var fed = false
    private var allFed = false
    private var ended = false
    val named: VideoColours?

    init {
        try {
            val format = open(extractor, path)
            open(scout, path)
            val mime = format.getString(MediaFormat.KEY_MIME) ?: throw UnfitMovie("a picture track of no kind")
            if (mime == MediaFormat.MIMETYPE_VIDEO_DOLBY_VISION) throw UnfitMovie("Dolby Vision")
            val transfer = format.whole(MediaFormat.KEY_COLOR_TRANSFER)
            if (transfer == MediaFormat.COLOR_TRANSFER_ST2084 || transfer == MediaFormat.COLOR_TRANSFER_HLG) throw UnfitMovie("HDR")
            turns = Math.floorMod((format.whole(MediaFormat.KEY_ROTATION) ?: 0) / 90, 4)
            val full = format.whole(MediaFormat.KEY_COLOR_RANGE) == MediaFormat.COLOR_RANGE_FULL
            named = when (format.whole(MediaFormat.KEY_COLOR_STANDARD)) {
                MediaFormat.COLOR_STANDARD_BT709 -> if (full) VideoColours.BT709_FULL else VideoColours.BT709
                MediaFormat.COLOR_STANDARD_BT601_NTSC, MediaFormat.COLOR_STANDARD_BT601_PAL ->
                    if (full) VideoColours.BT601_FULL else VideoColours.BT601
                else -> null
            }
            format.setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible)
            val c = MediaCodec.createDecoderByType(mime)
            codec = c
            c.configure(format, null, null, 0)
            c.start()
        } catch (e: Throwable) {
            release()
            throw e
        }
    }

    /** Opens the movie's picture track in [x]; its format. */
    private fun open(x: MediaExtractor, path: String): MediaFormat {
        x.setDataSource(path)
        val track = (0 until x.trackCount).firstOrNull {
            x.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith("video/") == true
        } ?: throw UnfitMovie("no picture track")
        x.selectTrack(track)
        return x.getTrackFormat(track)
    }

    override fun startFrom(us: Long) {
        extractor.seekTo(us, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
        // (one flushed before anything went in would want the movie's own settings again)
        if (fed) codec?.flush()
        allFed = false
        ended = false
    }

    override fun keyBefore(us: Long): Long? {
        scout.seekTo(us, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
        return scout.sampleTime.takeIf { it >= 0 }
    }

    override fun next(): Held<VideoPicture>? {
        val codec = codec ?: return null
        val until = SystemClock.uptimeMillis() + PATIENCE
        while (!ended) {
            while (!allFed) {
                val i = codec.dequeueInputBuffer(0)
                if (i < 0) break
                val n = codec.getInputBuffer(i)?.let { extractor.readSampleData(it, 0) } ?: -1
                if (n < 0) {
                    codec.queueInputBuffer(i, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                    allFed = true
                } else {
                    codec.queueInputBuffer(i, 0, n, extractor.sampleTime, 0)
                    extractor.advance()
                }
                fed = true
            }
            val o = codec.dequeueOutputBuffer(info, WAIT)
            if (o >= 0) {
                if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) ended = true
                // (the end comes with no picture, or with the last)
                if (info.size == 0) {
                    codec.releaseOutputBuffer(o, false)
                    continue
                }
                return Held(info.presentationTimeUs, { read(codec, o) }, { codec.releaseOutputBuffer(o, false) })
            }
            check(SystemClock.uptimeMillis() < until) { "the decoder gave no picture for $PATIENCE ms" }
        }
        return null
    }

    private fun read(codec: MediaCodec, buffer: Int): VideoPicture {
        val image = codec.getOutputImage(buffer) ?: throw UnfitMovie("a decoder that shows no planes")
        // (10-bit pictures among them: the system makes 8 bits of them its own way)
        if (image.format != android.graphics.ImageFormat.YUV_420_888) throw UnfitMovie("pictures of format ${image.format}")
        return planesOf(image)
    }

    private fun planesOf(image: Image): VideoPicture {
        val crop = image.cropRect
        val (w, h) = crop.width() to crop.height()
        val (luma, blue, red) = image.planes
        if (luma.pixelStride != 1 || blue.rowStride != red.rowStride || blue.pixelStride != red.pixelStride) {
            throw UnfitMovie("planes laid out unlike each other")
        }
        val (cw, ch) = (w + 1) / 2 to (h + 1) / 2
        val runs = arrayOf(
            run(luma, crop.left, crop.top, w, h),
            run(blue, crop.left / 2, crop.top / 2, cw, ch),
            run(red, crop.left / 2, crop.top / 2, cw, ch),
        )
        val bytes = ByteArray(runs.sumOf { it.remaining() })
        val at = IntArray(3)
        var end = 0
        for ((k, r) in runs.withIndex()) {
            at[k] = end
            val n = r.remaining()
            r.get(bytes, end, n)
            end += n
        }
        val planes = PicturePlanes(
            lumaRow = luma.rowStride.toUInt(),
            blueAt = at[1].toUInt(),
            redAt = at[2].toUInt(),
            chromaRow = blue.rowStride.toUInt(),
            chromaStep = blue.pixelStride.toUInt(),
            turns = turns.toUInt(),
            colours = named ?: VideoColours.BT601,
        )
        return VideoPicture(w.toUInt(), h.toUInt(), bytes, PictureLayout.Planes(planes))
    }

    /** The bytes of a plane from its value ([x], [y]) to the last of a part [w] × [h]. */
    private fun run(plane: Image.Plane, x: Int, y: Int, w: Int, h: Int): ByteBuffer {
        val b = plane.buffer.duplicate()
        val from = b.position() + y * plane.rowStride + x * plane.pixelStride
        b.limit(from + (h - 1) * plane.rowStride + (w - 1) * plane.pixelStride + 1)
        b.position(from)
        return b
    }

    fun release() {
        runCatching { codec?.release() }
        codec = null
        runCatching { extractor.release() }
        runCatching { scout.release() }
    }

    private fun MediaFormat.whole(key: String): Int? = if (containsKey(key)) runCatching { getInteger(key) }.getOrNull() else null

    private companion object {
        /** How long a decoder may give nothing before it counts as gone (ms), and each wait (µs). */
        const val PATIENCE = 2_000L
        const val WAIT = 5_000L
    }
}
