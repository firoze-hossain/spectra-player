package org.novaos.spectra.mobile

import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMetadataRetriever
import android.view.Surface
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import kotlin.concurrent.thread
import kotlin.math.abs

/**
 * Hardware-accelerated Android video decoder powered by `MediaExtractor` + `MediaCodec`.
 * - Plays H.264 High/Main/Baseline, HEVC (H.265), VP9, and AV1 up to 4K/60fps.
 * - Reports exact container duration (`MediaFormat.KEY_DURATION` + `MediaMetadataRetriever` fallback).
 * - Reports exact display video dimensions (respecting rotation metadata) so portrait & landscape
 *   always preserve aspect ratio with zero stretching (just like VLC mobile).
 * - Keeps the last frame visible during seek (`forceRenderNext`) so seeking never flashes black.
 */
class AndroidVideoPlayer(
    private val getPositionMs: () -> Long,
    private val getDurationMs: () -> Long,
    private val getState: () -> Int,
    private val onDurationDetected: (Long) -> Unit,
    private val onVideoSizeChanged: (Int, Int) -> Unit,
    private val onVideoActiveChanged: (Boolean) -> Unit,
) {
    private val running = AtomicBoolean(false)
    private val pendingSeekMs = AtomicLong(-1L)
    private var worker: Thread? = null

    @Volatile
    private var currentPath: String? = null

    @Volatile
    private var targetSurface: Surface? = null

    fun setSurface(surface: Surface?) {
        targetSurface = surface
        val path = currentPath
        if (surface != null && surface.isValid && path != null && !running.get()) {
            startDecoder(path, surface)
        } else if (surface == null) {
            stopWorker()
        }
    }

    fun open(path: String) {
        currentPath = path
        pendingSeekMs.set(-1L)
        stopWorker()

        // Immediately query container metadata synchronously so duration & aspect ratio
        // are exact from frame 1 (never showing 01:00 or stretched portrait video).
        probeMetadata(path)

        val surface = targetSurface
        if (surface != null && surface.isValid) {
            startDecoder(path, surface)
        }
    }

    private fun probeMetadata(path: String) {
        val mmr = MediaMetadataRetriever()
        try {
            mmr.setDataSource(path)
            val durStr = mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)
            val durMs = durStr?.toLongOrNull() ?: 0L
            if (durMs > 0L) {
                onDurationDetected(durMs)
            }
            val rawW = mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)?.toIntOrNull() ?: 0
            val rawH = mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)?.toIntOrNull() ?: 0
            val rot = mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_ROTATION)?.toIntOrNull() ?: 0
            if (rawW > 0 && rawH > 0) {
                if (rot == 90 || rot == 270) {
                    onVideoSizeChanged(rawH, rawW)
                } else {
                    onVideoSizeChanged(rawW, rawH)
                }
            }
        } catch (_: Throwable) {
        } finally {
            try {
                mmr.release()
            } catch (_: Throwable) {
            }
        }
    }

    /** Schedules an immediate seek without restarting the decoder or flashing black. */
    fun seekTo(targetMs: Long) {
        pendingSeekMs.set(targetMs.coerceAtLeast(0L))
    }

    fun stop() {
        currentPath = null
        pendingSeekMs.set(-1L)
        stopWorker()
        onVideoActiveChanged(false)
    }

    private fun stopWorker() {
        running.set(false)
        worker?.interrupt()
        worker?.join(500)
        worker = null
    }

    private fun startDecoder(path: String, surface: Surface) {
        if (running.getAndSet(true)) return
        worker = thread(name = "spectra-mediacodec", start = true) {
            var extractor: MediaExtractor? = null
            var codec: MediaCodec? = null
            try {
                extractor = MediaExtractor().apply { setDataSource(path) }
                var videoTrackIdx = -1
                var format: MediaFormat? = null
                var maxDurationMs = 0L

                for (i in 0 until extractor.trackCount) {
                    val f = extractor.getTrackFormat(i)
                    if (f.containsKey(MediaFormat.KEY_DURATION)) {
                        val durMs = f.getLong(MediaFormat.KEY_DURATION) / 1000L
                        if (durMs > maxDurationMs) {
                            maxDurationMs = durMs
                        }
                    }
                    val mime = f.getString(MediaFormat.KEY_MIME) ?: continue
                    if (videoTrackIdx < 0 && mime.startsWith("video/")) {
                        videoTrackIdx = i
                        format = f
                    }
                }

                if (maxDurationMs > 0L) {
                    onDurationDetected(maxDurationMs)
                }

                if (videoTrackIdx < 0 || format == null) {
                    onVideoActiveChanged(false)
                    return@thread
                }

                // Report exact display dimensions respecting rotation metadata.
                val fw = if (format.containsKey(MediaFormat.KEY_WIDTH)) format.getInteger(MediaFormat.KEY_WIDTH) else 0
                val fh = if (format.containsKey(MediaFormat.KEY_HEIGHT)) format.getInteger(MediaFormat.KEY_HEIGHT) else 0
                val frot = if (format.containsKey(MediaFormat.KEY_ROTATION)) format.getInteger(MediaFormat.KEY_ROTATION) else 0
                if (fw > 0 && fh > 0) {
                    if (frot == 90 || frot == 270) {
                        onVideoSizeChanged(fh, fw)
                    } else {
                        onVideoSizeChanged(fw, fh)
                    }
                }

                val mime = format.getString(MediaFormat.KEY_MIME) ?: return@thread
                extractor.selectTrack(videoTrackIdx)
                codec = MediaCodec.createDecoderByType(mime).apply {
                    configure(format, surface, null, 0)
                    start()
                }
                onVideoActiveChanged(true)

                val info = MediaCodec.BufferInfo()
                var sawInputEos = false
                var sawOutputEos = false
                var lastRenderedPtsMs = -1L
                var forceRenderNext = true

                while (running.get()) {
                    // Ensure Rust never overwrites the real container duration with a 60_000ms fallback.
                    if (maxDurationMs > 0L && abs(getDurationMs() - maxDurationMs) > 500L) {
                        onDurationDetected(maxDurationMs)
                    }

                    // 0 = Stopped, 1 = Playing, 2 = Paused, 3 = Buffering, 4 = Ended
                    val state = getState()
                    val explicitSeek = pendingSeekMs.getAndSet(-1L)
                    val clockMs = getPositionMs()
                    val driftSeek =
                        if (lastRenderedPtsMs >= 0L && abs(clockMs - lastRenderedPtsMs) > 2500L) {
                            clockMs
                        } else {
                            -1L
                        }
                    val seekTarget = if (explicitSeek >= 0L) explicitSeek else driftSeek

                    if (seekTarget >= 0L) {
                        try {
                            extractor.seekTo(seekTarget * 1000L, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
                            codec.flush()
                            sawInputEos = false
                            sawOutputEos = false
                            forceRenderNext = true
                            lastRenderedPtsMs = seekTarget
                        } catch (_: Throwable) {
                        }
                    }

                    if (state == 0) {
                        Thread.sleep(20)
                        continue
                    }
                    if (state == 2 && !forceRenderNext) {
                        Thread.sleep(16)
                        continue
                    }
                    if (sawOutputEos && explicitSeek < 0L) {
                        Thread.sleep(20)
                        continue
                    }

                    if (!sawInputEos) {
                        val inIdx = codec.dequeueInputBuffer(5_000)
                        if (inIdx >= 0) {
                            val inBuf = codec.getInputBuffer(inIdx)
                            if (inBuf != null) {
                                val sampleSize = extractor.readSampleData(inBuf, 0)
                                if (sampleSize < 0) {
                                    codec.queueInputBuffer(
                                        inIdx, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM
                                    )
                                    sawInputEos = true
                                } else {
                                    val ptsUs = extractor.sampleTime
                                    codec.queueInputBuffer(inIdx, 0, sampleSize, ptsUs, 0)
                                    extractor.advance()
                                }
                            }
                        }
                    }

                    val outIdx = codec.dequeueOutputBuffer(info, 5_000)
                    if (outIdx == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                        val outFmt = codec.outputFormat
                        val ow = if (outFmt.containsKey(MediaFormat.KEY_WIDTH)) outFmt.getInteger(MediaFormat.KEY_WIDTH) else 0
                        val oh = if (outFmt.containsKey(MediaFormat.KEY_HEIGHT)) outFmt.getInteger(MediaFormat.KEY_HEIGHT) else 0
                        if (ow > 0 && oh > 0) {
                            onVideoSizeChanged(ow, oh)
                        }
                    } else if (outIdx >= 0) {
                        if ((info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) {
                            sawOutputEos = true
                        }
                        val ptsMs = info.presentationTimeUs / 1000L
                        val targetMs = getPositionMs()
                        val diffMs = ptsMs - targetMs

                        if (!forceRenderNext && diffMs > 12L && diffMs < 500L) {
                            Thread.sleep((diffMs - 4L).coerceAtMost(40L))
                        }

                        // Always render the first frame after open/seek so the screen never flashes black.
                        val render = forceRenderNext || diffMs > -200L || lastRenderedPtsMs < 0L
                        codec.releaseOutputBuffer(outIdx, render)
                        if (render) {
                            lastRenderedPtsMs = ptsMs
                            forceRenderNext = false
                        }
                    }
                }
            } catch (_: Throwable) {
                // Keep surface active until explicitly stopped so transient errors don't flash black.
            } finally {
                try {
                    codec?.stop()
                } catch (_: Throwable) {
                }
                try {
                    codec?.release()
                } catch (_: Throwable) {
                }
                try {
                    extractor?.release()
                } catch (_: Throwable) {
                }
                running.set(false)
            }
        }
    }
}
