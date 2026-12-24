package io.github.artcraftandroid.tooncraft.video

import android.graphics.Bitmap
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.os.SystemClock
import io.github.artcraftandroid.tooncraft.RunLog
import io.github.artcraftandroid.tooncraft.audio.SoundServices
import io.github.artcraftandroid.tooncraft.audio.decodedOrNone
import io.github.artcraftandroid.tooncraft.core.LogLevel
import io.github.artcraftandroid.tooncraft.core.PictureLayout
import io.github.artcraftandroid.tooncraft.core.SoundSamples
import io.github.artcraftandroid.tooncraft.core.VideoColours
import io.github.artcraftandroid.tooncraft.core.VideoDecoder
import io.github.artcraftandroid.tooncraft.core.VideoFacts
import io.github.artcraftandroid.tooncraft.core.VideoPicture
import io.github.artcraftandroid.tooncraft.core.logNote
import io.github.artcraftandroid.tooncraft.core.videoColoursShown
import java.nio.ByteBuffer

/**
 * The app's movie decoder, as thin as it goes: what a movie is (its size, rate, length and whether
 * it has sound) and the picture showing at a time (of the movies the core holds open, as many as
 * Settings' Video Decoding Memory Usage allows; the core lets go of the rest); its sound through the
 * sound services. The core decides which pictures are wanted and keeps them.
 *
 * Pictures come through a decoder held open that reads on from one to the next ([MovieReader]). The
 * system's MediaMetadataRetriever goes back to the key picture before each and decodes on from
 * there, a second or more far from one: a video played with it stood still. It gives the pictures
 * where a movie can't be read on (HDR, no decoder to be had, one that fails), and one of each movie
 * to compare: a movie read on shows as the system shows it, or isn't read on.
 *
 * [decodeSound] reads a file's sound (a test's own, in a test).
 */
class VideoServices(private val decodeSound: (String) -> SoundSamples = SoundServices::decodeFile) : VideoDecoder {
    private val open = LinkedHashMap<String, MediaMetadataRetriever>()
    private val readers = HashMap<String, MovieReader>()

    /** What is known of the movies read on, for as long as the app runs. */
    private val known = HashMap<String, Known>()

    /** What [VideoServices] found out of a movie. */
    private class Known {
        /** The system's way with its colours, once a picture told. */
        var colours: VideoColours? = null

        /** How often a picture was compared that didn't tell (without colour). */
        var asked = 0

        /** It can't be read on. */
        var unfit = false

        /** How often reading on failed since it was closed or gave a picture. */
        var failures = 0
    }

    @Synchronized
    override fun probe(path: String): VideoFacts? = try {
        val r = MediaMetadataRetriever()
        try {
            r.setDataSource(path)
            val w = r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)?.toIntOrNull()
            val h = r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)?.toIntOrNull()
            if (w == null || h == null) {
                null
            } else {
                // a movie turned by its tags shows turned
                val turn = r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION)?.toIntOrNull() ?: 0
                val (sw, sh) = if (turn % 180 != 0) h to w else w to h
                // (a length written as a decimal, or none: the tracks' own, else the core reads the
                // movie's)
                val ms = r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toDoubleOrNull()
                    ?.takeIf { it > 0 } ?: tracksLength(path)?.let { it / 1000.0 } ?: 0.0
                val count = r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_FRAME_COUNT)?.toIntOrNull()
                val sound = r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_HAS_AUDIO) == "yes"
                val seconds = ms / 1000.0
                val fps = frameRate(path) ?: if (count != null && seconds > 0) count / seconds else 30.0
                VideoFacts(sw.toUInt(), sh.toUInt(), fps, seconds, sound)
            }
        } finally {
            r.release()
        }
    } catch (e: Exception) {
        RunLog.failed("reading a movie", e, LogLevel.WARNING)
        null
    }

    /** The longest of the movie's tracks, as they name their lengths (microseconds). */
    private fun tracksLength(path: String): Long? {
        val x = MediaExtractor()
        return try {
            x.setDataSource(path)
            (0 until x.trackCount).map { x.getTrackFormat(it) }
                .filter { it.containsKey(MediaFormat.KEY_DURATION) }
                .maxOfOrNull { it.getLong(MediaFormat.KEY_DURATION) }
                ?.takeIf { it > 0 }
        } catch (e: Exception) {
            null
        } finally {
            x.release()
        }
    }

    /** The rate the movie's picture track names. */
    private fun frameRate(path: String): Double? {
        val x = MediaExtractor()
        return try {
            x.setDataSource(path)
            (0 until x.trackCount).map { x.getTrackFormat(it) }
                .firstOrNull { it.getString(MediaFormat.KEY_MIME)?.startsWith("video/") == true }
                ?.takeIf { it.containsKey(MediaFormat.KEY_FRAME_RATE) }
                ?.let { f ->
                    runCatching { f.getInteger(MediaFormat.KEY_FRAME_RATE).toDouble() }
                        .getOrElse { f.getFloat(MediaFormat.KEY_FRAME_RATE).toDouble() }
                }
                ?.takeIf { it > 0 }
        } catch (e: Exception) {
            null
        } finally {
            x.release()
        }
    }

    @Synchronized
    override fun picture(path: String, seconds: Double): VideoPicture? {
        val us = (seconds.coerceAtLeast(0.0) * 1_000_000).toLong()
        return readOn(path, us) ?: sought(path, us)
    }

    /** The picture showing at [us] through the movie's own decoder; null where it can't be read on. */
    private fun readOn(path: String, us: Long): VideoPicture? {
        val k = known.getOrPut(path) { Known() }
        if (k.unfit || k.failures >= FAILURES_MOST) return null
        return try {
            val r = readers[path]
            val p = if (r != null) r.at(us) else openReader(path, k, us)
            if (p != null) k.failures = 0
            p
        } catch (e: Exception) {
            letGoOfReader(path)
            // (the system took its decoder back, or has none to give: opened again for the next)
            k.unfit = e is UnfitMovie
            k.failures++
            RunLog.failed("reading a movie on", e, LogLevel.WARNING)
            null
        }
    }

    /**
     * Opens movie [path] to be read on and gives its picture at [us], the way the system makes its
     * colours found first where it isn't known yet. Null where other movies hold the decoders.
     */
    private fun openReader(path: String, k: Known, us: Long): VideoPicture? {
        if (readers.size >= READERS_MOST) {
            val (oldest, r) = readers.minByOrNull { it.value.used } ?: return null
            // (more movies playing at once than decoders: taking one from the other for each
            // picture costs more than the retriever)
            if (SystemClock.uptimeMillis() - r.used < IN_USE) return null
            letGoOfReader(oldest)
        }
        val r = MovieReader(path)
        readers[path] = r
        k.colours?.let {
            r.colours = it
            return r.at(us)
        }
        val p = r.at(us) ?: return null
        val shown = sought(path, us) ?: return p
        // (its own decoder isn't needed beside the reader's)
        open.remove(path)?.let { runCatching { it.release() } }
        val found = videoColoursShown(p, shown, r.named) ?: throw UnfitMovie("its pictures aren't as the system shows them")
        r.colours = found.colours
        if (found.sure || ++k.asked >= ASKED_MOST) k.colours = found.colours
        logNote(LogLevel.INFO, "video", "a movie of ${p.width} x ${p.height} read on, its colours ${found.colours}${if (found.sure) "" else " (not sure)"}")
        return shown
    }

    private fun letGoOfReader(path: String) {
        readers.remove(path)?.release()
    }

    /** The picture showing at [us] as the system's retriever gives it. */
    private fun sought(path: String, us: Long): VideoPicture? = try {
        val r = open.getOrPut(path) { MediaMetadataRetriever().also { it.setDataSource(path) } }
        // the picture showing then; where the system gives none (some decoders can't seek to any
        // picture, or not to the last ones), the nearest key picture, then the one before
        val frame = r.getFrameAtTime(us, MediaMetadataRetriever.OPTION_CLOSEST)
            ?: r.getFrameAtTime(us, MediaMetadataRetriever.OPTION_CLOSEST_SYNC)
            ?: r.getFrameAtTime(us, MediaMetadataRetriever.OPTION_PREVIOUS_SYNC)
        frame?.let { pixelsOf(it) }
    } catch (e: Exception) {
        RunLog.failed("decoding a movie's picture", e, LogLevel.WARNING)
        null
    }

    // (a sound too long to decode within the memory the app may take is none, as one that can't be read)
    override fun sound(path: String): SoundSamples? = decodedOrNone(
        tooBig = { io.github.artcraftandroid.tooncraft.RunLog.failed("decoding a sound too long for the app's memory", it, io.github.artcraftandroid.tooncraft.core.LogLevel.WARNING) },
    ) { decodeSound(path) }

    @Synchronized
    override fun close(path: String) {
        letGoOfReader(path)
        known[path]?.failures = 0
        open.remove(path)?.let { runCatching { it.release() } }
    }

    /** A bitmap's pixels as straight RGBA (movies are opaque, so premultiplied is the same). */
    private fun pixelsOf(b: Bitmap): VideoPicture {
        val argb = if (b.config == Bitmap.Config.ARGB_8888) b else b.copy(Bitmap.Config.ARGB_8888, false)
        val buf = ByteBuffer.allocate(argb.byteCount)
        argb.copyPixelsToBuffer(buf)
        return VideoPicture(argb.width.toUInt(), argb.height.toUInt(), buf.array(), PictureLayout.Rgba)
    }

    private companion object {
        /** The most movies read on at once (devices have few decoders), and how lately one was read
         *  to be in use (ms). */
        const val READERS_MOST = 3
        const val IN_USE = 500L

        /** Reading on is left once it failed this often one after another, until the movie is closed. */
        const val FAILURES_MOST = 3

        /** The most pictures compared to find the way with a movie's colours. */
        const val ASKED_MOST = 4
    }
}
