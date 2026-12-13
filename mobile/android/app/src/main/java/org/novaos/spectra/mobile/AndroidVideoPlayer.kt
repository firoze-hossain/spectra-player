package org.novaos.spectra.mobile

import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.view.Surface
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread
import kotlin.math.abs

/**
 * Hardware-accelerated Android video decoder powered by `MediaExtractor` + `MediaCodec`.
 * Plays H.264 High/Main/Baseline, HEVC (H.265), VP9, and AV1 (up to 4K/60fps) directly
 * onto a `Surface` with zero CPU copy, synced to Spectra's Rust audio clock (`getPositionMs`).
 */
class AndroidVideoPlayer(
    private val getPositionMs: () -> Long,
    private val getState: () -> Int,
    private val onVideoActiveChanged: (Boolean) -> Unit,
) {
    private val running = AtomicBoolean(false)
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
        stopWorker()
        val surface = targetSurface
        if (surface != null && surface.isValid) {
            startDecoder(path, surface)
        }
    }

    fun stop() {
        currentPath = null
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
                for (i in 0 until extractor.trackCount) {
                    val f = extractor.getTrackFormat(i)
                    val mime = f.getString(MediaFormat.KEY_MIME) ?: continue
                    if (mime.startsWith("video/")) {
                        videoTrackIdx = i
                        format = f
                        break
                    }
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

                while (running.get() && !sawOutputEos) {
                    // 0 = Stopped, 1 = Playing, 2 = Paused, 3 = Buffering, 4 = Ended
                    val state = getState()
                    if (state == 0 || state == 4) {
                        Thread.sleep(20)
                        continue
                    }
                    if (state == 2) {
                        Thread.sleep(16)
                        continue
                    }

                    val clockMs = getPositionMs()
                    // Handle user seek jumps cleanly
                    if (abs(clockMs - lastRenderedPtsMs) > 900L && lastRenderedPtsMs > 0L) {
                        extractor.seekTo(clockMs * 1000L, MediaExtractor.SEEK_TO_CLOSEST_SYNC)
                        codec.flush()
                        sawInputEos = false
                        sawOutputEos = false
                        lastRenderedPtsMs = clockMs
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

                        if (diffMs > 12L && diffMs < 500L) {
                            Thread.sleep((diffMs - 4L).coerceAtMost(40L))
                        }
                        // Drop very late frames to stay tightly in sync with the audio clock
                        val render = diffMs > -120L || lastRenderedPtsMs == 0L
                        codec.releaseOutputBuffer(outIdx, render)
                        if (render) {
                            lastRenderedPtsMs = ptsMs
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
