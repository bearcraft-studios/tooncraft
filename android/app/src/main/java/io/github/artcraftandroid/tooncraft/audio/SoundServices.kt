package io.github.artcraftandroid.tooncraft.audio

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.AudioTimestamp
import android.media.AudioTrack
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaRecorder
import android.net.Uri
import io.github.artcraftandroid.tooncraft.core.LogLevel
import io.github.artcraftandroid.tooncraft.core.Session
import io.github.artcraftandroid.tooncraft.core.SoundOut
import io.github.artcraftandroid.tooncraft.core.SoundSamples
import io.github.artcraftandroid.tooncraft.core.logLine
import io.github.artcraftandroid.tooncraft.core.soundSilenceBefore
import java.io.ByteArrayOutputStream
import java.nio.ByteOrder

/**
 * The app's sound services, as thin as they go: files decoded by the system (MediaExtractor and
 * MediaCodec: MP3, AAC, FLAC, movies' sound), the speaker fed from the core's deck, the microphone
 * handed to the core while recording, and a movie's sound through the system's AAC encoder.
 * Everything that decides anything is in the core.
 */
object SoundServices {
    private const val TIMEOUT = 10_000L

    /** The speaker's rate, and the frames it is given at a time. */
    private const val RATE = 44_100
    private const val CHUNK = 512

    /** The sound of [uri] (a sound file or a movie) as 16-bit samples at its own rate and channels. */
    fun decode(context: Context, uri: Uri): SoundSamples {
        val extractor = MediaExtractor()
        try {
            extractor.setDataSource(context, uri, null)
        } catch (e: Exception) {
            extractor.release()
            throw e
        }
        return decodeFrom(extractor)
    }

    /** The sound of the file at [path] (a sound file or a movie), as [decode]. */
    fun decodeFile(path: String): SoundSamples {
        val extractor = MediaExtractor()
        try {
            extractor.setDataSource(path)
        } catch (e: Exception) {
            extractor.release()
            throw e
        }
        return decodeFrom(extractor)
    }

    private fun decodeFrom(extractor: MediaExtractor): SoundSamples {
        try {
            val track = (0 until extractor.trackCount).firstOrNull {
                extractor.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith("audio/") == true
            } ?: error("no sound in the file")
            extractor.selectTrack(track)
            val format = extractor.getTrackFormat(track)
            val codec = MediaCodec.createDecoderByType(format.getString(MediaFormat.KEY_MIME)!!)
            codec.configure(format, null, null, 0)
            codec.start()
            val out = ByteArrayOutputStream()
            var rate = format.getInteger(MediaFormat.KEY_SAMPLE_RATE)
            var channels = format.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
            var pcmFloat = false
            val info = MediaCodec.BufferInfo()
            var inputDone = false
            try {
                while (true) {
                    if (!inputDone) {
                        val i = codec.dequeueInputBuffer(TIMEOUT)
                        if (i >= 0) {
                            val buf = codec.getInputBuffer(i)!!
                            val n = extractor.readSampleData(buf, 0)
                            if (n < 0) {
                                codec.queueInputBuffer(i, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                                inputDone = true
                            } else {
                                codec.queueInputBuffer(i, 0, n, extractor.sampleTime, 0)
                                extractor.advance()
                            }
                        }
                    }
                    val o = codec.dequeueOutputBuffer(info, TIMEOUT)
                    if (o == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                        val f = codec.outputFormat
                        rate = f.getInteger(MediaFormat.KEY_SAMPLE_RATE)
                        channels = f.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
                        pcmFloat = f.containsKey(MediaFormat.KEY_PCM_ENCODING) &&
                            f.getInteger(MediaFormat.KEY_PCM_ENCODING) == AudioFormat.ENCODING_PCM_FLOAT
                    } else if (o >= 0) {
                        val buf = codec.getOutputBuffer(o)!!
                        buf.position(info.offset)
                        buf.limit(info.offset + info.size)
                        // a movie's sound that starts after its pictures stays with them
                        if (out.size() == 0 && info.size > 0) {
                            out.write(soundSilenceBefore(info.presentationTimeUs, rate.toUInt(), channels.toUShort()))
                        }
                        if (pcmFloat) {
                            val floats = buf.order(ByteOrder.LITTLE_ENDIAN).asFloatBuffer()
                            while (floats.hasRemaining()) {
                                val v = (floats.get().coerceIn(-1f, 1f) * 32767f).toInt()
                                out.write(v and 0xFF)
                                out.write((v shr 8) and 0xFF)
                            }
                        } else {
                            val bytes = ByteArray(info.size)
                            buf.get(bytes)
                            out.write(bytes)
                        }
                        codec.releaseOutputBuffer(o, false)
                        if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) break
                    }
                }
            } finally {
                codec.stop()
                codec.release()
            }
            return SoundSamples(rate.toUInt(), channels.toUShort(), out.toByteArray())
        } finally {
            extractor.release()
        }
    }

    /**
     * The speaker, fed from [out] on a thread of its own while it runs (see [SpeakerFeed]), telling
     * the core when the device plays what it was given (its timestamps) as often as the core asks. One
     * the system takes back is opened again; the log says what was lost and got back.
     */
    class Output(private val out: SoundOut) {
        private val feed = SpeakerFeed(
            render = { out.render(CHUNK.toUInt()) },
            open = { TrackSpeaker(out) },
            told = { why ->
                if (why != null) {
                    logLine(LogLevel.WARNING, "sound", "the sound output was lost, opened again until it plays: $why")
                } else {
                    logLine(LogLevel.INFO, "sound", "the sound output is back")
                }
            },
        )

        /** The app out of sight ([on]): the speaker paused and nothing made for it; or back in front. */
        fun rest(on: Boolean) = feed.rest(on)

        fun stop() = feed.stop(500)
    }

    /** The system's sound output (an AudioTrack), playing from the start; throws when there is none to have. */
    private class TrackSpeaker(private val out: SoundOut) : Speaker {
        private val track: AudioTrack
        private val stamp = AudioTimestamp()
        private var lastStamp = Long.MIN_VALUE

        init {
            val min = AudioTrack.getMinBufferSize(RATE, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT)
            track = AudioTrack.Builder()
                .setAudioAttributes(
                    AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build(),
                )
                .setAudioFormat(
                    AudioFormat.Builder().setSampleRate(RATE).setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                        .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).build(),
                )
                .setBufferSizeInBytes(min.coerceAtLeast(4096))
                .setTransferMode(AudioTrack.MODE_STREAM)
                .build()
            try {
                track.play()
            } catch (e: IllegalStateException) {
                track.release()
                throw e
            }
            // what is written now is heard about a buffer (and the piece in hand) later, until the
            // device's timestamps say
            out.setOutput(RATE.toUInt(), (track.bufferSizeInFrames + CHUNK) / RATE.toDouble())
        }

        override fun write(samples: ByteArray): Int {
            val took = track.write(samples, 0, samples.size)
            if (took > 0) tellWhenHeard()
            return took
        }

        /** The device's latest timestamp (a frame and when it was heard), when the core wants one. */
        private fun tellWhenHeard() {
            if (!out.wantsTimestamp() || !track.getTimestamp(stamp)) return
            if (stamp.nanoTime == lastStamp || stamp.framePosition < 0) return
            lastStamp = stamp.nanoTime
            out.presented(stamp.framePosition.toULong(), (System.nanoTime() - stamp.nanoTime) / 1e9)
        }

        override fun pause() = track.pause()

        override fun play() = track.play()

        override fun release() {
            runCatching { track.stop() }
            track.release()
        }
    }

    /** The microphone (44.1 kHz stereo where it allows, else mono), its samples to the core. */
    class Input(private val session: Session) {
        @Volatile private var running = true
        private val thread: Thread

        init {
            thread = Thread({ record() }, "microphone").apply { start() }
        }

        @SuppressLint("MissingPermission")
        private fun record() {
            val rate = 44_100
            var channels = 2
            var mask = AudioFormat.CHANNEL_IN_STEREO
            var min = AudioRecord.getMinBufferSize(rate, mask, AudioFormat.ENCODING_PCM_16BIT)
            if (min <= 0) {
                channels = 1
                mask = AudioFormat.CHANNEL_IN_MONO
                min = AudioRecord.getMinBufferSize(rate, mask, AudioFormat.ENCODING_PCM_16BIT)
            }
            val rec = AudioRecord(MediaRecorder.AudioSource.MIC, rate, mask, AudioFormat.ENCODING_PCM_16BIT, min * 2)
            if (rec.state != AudioRecord.STATE_INITIALIZED) {
                rec.release()
                return
            }
            rec.startRecording()
            val buf = ByteArray(min)
            try {
                while (running) {
                    val n = rec.read(buf, 0, buf.size)
                    if (n > 0) session.recordingPush(buf.copyOf(n), rate.toUInt(), channels.toUShort())
                }
            } finally {
                rec.stop()
                rec.release()
            }
        }

        fun stop() {
            running = false
            thread.join(500)
        }
    }

    /**
     * A movie's sound (44.1 kHz stereo from [Session.exportAudio]) through the system's AAC encoder,
     * each access unit back to the core.
     */
    fun encodeMovieSound(s: Session, cancelled: () -> Boolean) {
        val pcm = s.exportAudio() ?: return
        val rate = pcm.rate.toInt()
        val channels = pcm.channels.toInt()
        val format = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, rate, channels).apply {
            setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
            setInteger(MediaFormat.KEY_BIT_RATE, 128_000)
            setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 16_384)
        }
        val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC)
        codec.configure(format, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
        codec.start()
        val info = MediaCodec.BufferInfo()
        val bytes = pcm.samples
        val frameBytes = 2 * channels
        var at = 0
        var inputDone = false
        // an encoder that takes and gives nothing for the core's bound is given up on, not waited on for good
        val stallMs = (io.github.artcraftandroid.tooncraft.core.exportStallSeconds() * 1000.0).toLong()
        var lastProgress = android.os.SystemClock.uptimeMillis()
        try {
            while (true) {
                if (cancelled()) return
                if (android.os.SystemClock.uptimeMillis() - lastProgress > stallMs) {
                    error("the system's sound encoder stopped for ${stallMs / 1000} s")
                }
                if (!inputDone) {
                    val i = codec.dequeueInputBuffer(TIMEOUT)
                    if (i >= 0) {
                        lastProgress = android.os.SystemClock.uptimeMillis()
                        val buf = codec.getInputBuffer(i)!!
                        val n = minOf(buf.remaining() / frameBytes * frameBytes, bytes.size - at)
                        val pts = at.toLong() / frameBytes * 1_000_000L / rate
                        if (n <= 0) {
                            codec.queueInputBuffer(i, 0, 0, pts, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                            inputDone = true
                        } else {
                            buf.put(bytes, at, n)
                            codec.queueInputBuffer(i, 0, n, pts, 0)
                            at += n
                        }
                    }
                }
                val o = codec.dequeueOutputBuffer(info, TIMEOUT)
                if (o == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                    codec.outputFormat.getByteBuffer("csd-0")?.let {
                        val b = ByteArray(it.remaining())
                        it.get(b)
                        s.exportAudioConfig(b)
                    }
                } else if (o >= 0) {
                    lastProgress = android.os.SystemClock.uptimeMillis()
                    val buf = codec.getOutputBuffer(o)!!
                    if (info.size > 0) {
                        buf.position(info.offset)
                        buf.limit(info.offset + info.size)
                        val unit = ByteArray(info.size)
                        buf.get(unit)
                        if (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG != 0) {
                            s.exportAudioConfig(unit)
                        } else {
                            s.exportAudioUnit(unit)
                        }
                    }
                    codec.releaseOutputBuffer(o, false)
                    if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) break
                }
            }
        } finally {
            try {
                codec.stop()
            } catch (_: Exception) {
            }
            codec.release()
        }
    }
}
