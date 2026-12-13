package org.novaos.spectra.mobile

import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.view.Surface
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import kotlin.concurrent.thread
import kotlin.math.abs

/**
 * Hardware-accelerated Android video decoder powered by `MediaExtractor` + `MediaCodec`.
 * Plays H.264 High/Main/Baseline, HEVC (H.265), VP9, and AV1 (up to 4K/60fps) directly
 * onto a `Surface` with zero CPU copy, accurate container duration reporting, smooth
 * frame-guaranteed seeking (no black screen flash), and audio-clock synchronization.
 */
class AndroidVideoPlayer(
    private val getPositionMs: () -> Long,
    private val getState: () -> Int,
    private val onDurationDetected: (Long) -> Unit,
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
        val surface = targetSurface
        if (surface != null && surface.isValid) {
            startDecoder(path, surface)
        }
    }

    /** Schedules an immediate seek without restarting the decoder or flashing a black screen. */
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

                // Always report real container duration even for audio-only files.
                if (maxDurationMs > 0L) {
                    onDurationDetected(maxDurationMs)
                }

                if (videoTrackIdx < 0 || format == null) {
                    onVideoActiveChanged(false)
                    return@thread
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
                var lastRenderedPtsMs = 0L
                var forceRenderNext = true

                // Re-push duration periodically if Rust backend overwrote it after probe finished.
                var lastDurationSyncMs = 0L

                while (running.get()) {
                    val now = System.currentTimeMillis()
                    if (maxDurationMs > 0L && now - lastDurationSyncMs > 1000L) {
                        onDurationDetected(maxDurationMs)
                        lastDurationSyncMs = now
                    }

                    // 0 = Stopped, 1 = Playing, 2 = Paused, 3 = Buffering, 4 = Ended
                    val state = getState()
                    val explicitSeek = pendingSeekMs.getAndSet(-1L)
                    val clockMs = getPositionMs()
                    val driftSeek =
                        if (lastRenderedPtsMs > 0L && abs(clockMs - lastRenderedPtsMs) > 1000L) {
                            clockMs
                        } else {
                            -1L
                        }
                    val seekTarget = if (explicitSeek >= 0L) explicitSeek else driftSeek

                    if (seekTarget >= 0L) {
                        extractor.seekTo(seekTarget * 1000L, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
                        try {
                            codec.flush()
                        } catch (_: Throwable) {
                        }
                        sawInputEos = false
                        sawOutputEos = false
                        // Always render the very first frame after a seek so the screen never goes black.
                        forceRenderNext = true
                        lastRenderedPtsMs = seekTarget
                    }

                    if (state == 0 || state == 4 || sawOutputEos) {
                        Thread.sleep(20)
                        continue
                    }
                    if (state == 2 && !forceRenderNext) {
                        Thread.sleep(16)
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
                    if (outIdx >= 0) {
                        if ((info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) {
                            sawOutputEos = true
                        }
                        val ptsMs = info.presentationTimeUs / 1000L
                        val targetMs = getPositionMs()
                        val diffMs = ptsMs - targetMs

                        if (!forceRenderNext && diffMs > 12L && diffMs < 500L) {
                            Thread.sleep((diffMs - 4L).coerceAtMost(40L))
                        }

                        // Always display the first frame after open/seek; otherwise drop very late frames.
                        val render = forceRenderNext || diffMs > -150L || lastRenderedPtsMs == 0L
                        codec.releaseOutputBuffer(outIdx, render)
                        if (render) {
                            lastRenderedPtsMs = ptsMs
                            forceRenderNext = false
                        }
                    }
                }
            } catch (_: Throwable) {
                onVideoActiveChanged(false)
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
