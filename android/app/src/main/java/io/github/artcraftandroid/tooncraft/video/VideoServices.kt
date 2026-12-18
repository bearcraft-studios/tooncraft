package io.github.artcraftandroid.tooncraft.video

import android.graphics.Bitmap
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import io.github.artcraftandroid.tooncraft.audio.SoundServices
import io.github.artcraftandroid.tooncraft.core.SoundSamples
import io.github.artcraftandroid.tooncraft.core.VideoDecoder
import io.github.artcraftandroid.tooncraft.core.VideoFacts
import io.github.artcraftandroid.tooncraft.core.VideoPicture
import java.nio.ByteBuffer

/**
 * The app's movie decoder, as thin as it goes: what a movie is (its size, rate, length and whether
 * it has sound) and the picture showing at a time, through the system's MediaMetadataRetriever (the
 * movies the core holds open, as many as Settings' Video Decoding Memory Usage allows; the core lets
 * go of the rest); its sound through the sound services. The core decides which pictures are wanted
 * and keeps them.
 */
class VideoServices : VideoDecoder {
    private val open = LinkedHashMap<String, MediaMetadataRetriever>()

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
        io.github.artcraftandroid.tooncraft.RunLog.failed("reading a movie", e, io.github.artcraftandroid.tooncraft.core.LogLevel.WARNING)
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
    override fun picture(path: String, seconds: Double): VideoPicture? = try {
        val r = open.getOrPut(path) { MediaMetadataRetriever().also { it.setDataSource(path) } }
        val us = (seconds.coerceAtLeast(0.0) * 1_000_000).toLong()
        // the picture showing then; where the system gives none (some decoders can't seek to any
        // picture, or not to the last ones), the nearest key picture, then the one before
        val frame = r.getFrameAtTime(us, MediaMetadataRetriever.OPTION_CLOSEST)
            ?: r.getFrameAtTime(us, MediaMetadataRetriever.OPTION_CLOSEST_SYNC)
            ?: r.getFrameAtTime(us, MediaMetadataRetriever.OPTION_PREVIOUS_SYNC)
        frame?.let { pixelsOf(it) }
    } catch (e: Exception) {
        io.github.artcraftandroid.tooncraft.RunLog.failed("decoding a movie's picture", e, io.github.artcraftandroid.tooncraft.core.LogLevel.WARNING)
        null
    }

    override fun sound(path: String): SoundSamples? = try {
        SoundServices.decodeFile(path)
    } catch (e: Exception) {
        null
    }

    @Synchronized
    override fun close(path: String) {
        open.remove(path)?.let { runCatching { it.release() } }
    }

    /** A bitmap's pixels as straight RGBA (movies are opaque, so premultiplied is the same). */
    private fun pixelsOf(b: Bitmap): VideoPicture {
        val argb = if (b.config == Bitmap.Config.ARGB_8888) b else b.copy(Bitmap.Config.ARGB_8888, false)
        val buf = ByteBuffer.allocate(argb.byteCount)
        argb.copyPixelsToBuffer(buf)
        return VideoPicture(argb.width.toUInt(), argb.height.toUInt(), buf.array())
    }
}
