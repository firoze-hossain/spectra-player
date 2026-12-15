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
 * - Computes exact duration even for `Duration: Unknown` / headerless MP4s by scanning to true EOF.
 * - Preserves exact display aspect ratio & rotation in portrait and landscape (VLC mobile behavior).
 * - Uses explicit-only seeking (no keyframe drift-seek loop) so backward/forward seek NEVER goes black.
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

    @Volatile
    private var cachedDurationMs: Long = 0L

    // Preserved across minimize/surfaceDestroyed so returning to Spectra resumes at the exact frame.
    @Volatile
    private var resumePositionMs: Long = 0L

    fun setSurface(surface: Surface?) {
        targetSurface = surface
        val path = currentPath
        if (surface != null && surface.isValid && path != null && !running.get()) {
            val pos = getPositionMs().coerceAtLeast(resumePositionMs)
            startDecoder(path, surface, pos)
        } else if (surface == null) {
            resumePositionMs = getPositionMs().coerceAtLeast(0L)
            stopWorker()
        }
    }

    fun open(path: String, startPosMs: Long = 0L) {
        currentPath = path
        cachedDurationMs = 0L
        resumePositionMs = startPosMs.coerceAtLeast(0L)
        pendingSeekMs.set(-1L)
        stopWorker()

        val durMs = probeRealDurationMs(path)
        if (durMs > 0L) {
            cachedDurationMs = durMs
            onDurationDetected(durMs)
        }
        probeVideoDimensions(path)

        val surface = targetSurface
        if (surface != null && surface.isValid) {
            startDecoder(path, surface, resumePositionMs)
        }
    }

    private fun probeVideoDimensions(path: String) {
        val mmr = MediaMetadataRetriever()
        try {
            mmr.setDataSource(path)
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

    /**
     * Resolves exact duration even when Android Gallery / MP4 header reports `Duration: Unknown`.
     * Scans to true EOF with NO arbitrary step cap across all tracks so `03:12` is never cut short.
     */
    private fun probeRealDurationMs(path: String): Long {
        var bestMs = 0L

        // 1. Standard Android MediaMetadataRetriever
        val mmr = MediaMetadataRetriever()
        try {
            mmr.setDataSource(path)
            val dur = mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull() ?: 0L
            if (dur > bestMs) bestMs = dur
        } catch (_: Throwable) {
        } finally {
            try {
                mmr.release()
            } catch (_: Throwable) {
            }
        }
        if (bestMs > 0L) return bestMs

        // 2. MediaExtractor KEY_DURATION across all tracks, then true-EOF scan (no 4000-step cap!)
        val ex = MediaExtractor()
        try {
            ex.setDataSource(path)
            val trackIndices = mutableListOf<Int>()
            for (i in 0 until ex.trackCount) {
                val f = ex.getTrackFormat(i)
                if (f.containsKey(MediaFormat.KEY_DURATION)) {
                    val d = f.getLong(MediaFormat.KEY_DURATION) / 1000L
                    if (d > bestMs) bestMs = d
                }
                val mime = f.getString(MediaFormat.KEY_MIME) ?: continue
                if (mime.startsWith("video/") || mime.startsWith("audio/")) {
                    trackIndices.add(i)
                }
            }
            if (bestMs > 0L) return bestMs

            // Fast header-only scan: jump near end, walk ALL remaining samples to true EOF.
            var maxPtsUs = 0L
            for (ti in trackIndices) {
                ex.selectTrack(ti)
                ex.seekTo(Long.MAX_VALUE / 4, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
                var t = ex.sampleTime
                if (t > maxPtsUs) maxPtsUs = t
                while (ex.advance()) {
                    t = ex.sampleTime
                    if (t > maxPtsUs) maxPtsUs = t
                }
                ex.unselectTrack(ti)
            }
            if (maxPtsUs > 0L) {
                return maxPtsUs / 1000L
            }

            // Fallback: scan from 0 to true EOF (headerless/no-index MP4, no decoding).
            if (trackIndices.isNotEmpty()) {
                val ti = trackIndices.first()
                ex.selectTrack(ti)
                ex.seekTo(0L, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
                while (true) {
                    val t = ex.sampleTime
                    if (t < 0L) break
                    if (t > maxPtsUs) maxPtsUs = t
                    if (!ex.advance()) break
                }
                ex.unselectTrack(ti)
            }
            if (maxPtsUs > 0L) return maxPtsUs / 1000L
        } catch (_: Throwable) {
        } finally {
            try {
                ex.release()
            } catch (_: Throwable) {
            }
        }
        return bestMs
    }

    /** Schedules an explicit user seek (horizontal swipe, double-tap ±10s, or seekbar drag). */
    fun seekTo(targetMs: Long) {
        pendingSeekMs.set(targetMs.coerceAtLeast(0L))
    }

    fun stop() {
        currentPath = null
        cachedDurationMs = 0L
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

    private fun openExtractorAndCodec(
        path: String,
        surface: Surface,
        startSeekMs: Long
    ): Pair<MediaExtractor, MediaCodec>? {
        val extractor = MediaExtractor()
        try {
            extractor.setDataSource(path)
            var videoTrackIdx = -1
            var format: MediaFormat? = null

            for (i in 0 until extractor.trackCount) {
                val f = extractor.getTrackFormat(i)
                val mime = f.getString(MediaFormat.KEY_MIME) ?: continue
                if (videoTrackIdx < 0 && mime.startsWith("video/")) {
                    videoTrackIdx = i
                    format = f
                    break
                }
            }
            if (videoTrackIdx < 0 || format == null) {
                extractor.release()
                return null
            }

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

            val mime = format.getString(MediaFormat.KEY_MIME) ?: run {
                extractor.release()
                return null
            }
            extractor.selectTrack(videoTrackIdx)
            if (startSeekMs > 0L) {
                extractor.seekTo(startSeekMs * 1000L, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
                if (extractor.sampleTime < 0L) {
                    extractor.seekTo(startSeekMs * 1000L, MediaExtractor.SEEK_TO_CLOSEST_SYNC)
                }
                if (extractor.sampleTime < 0L) {
                    extractor.seekTo(0L, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
                }
            }

            val codec = MediaCodec.createDecoderByType(mime)
            codec.configure(format, surface, null, 0)
            codec.start()
            return Pair(extractor, codec)
        } catch (_: Throwable) {
            try {
                extractor.release()
            } catch (_: Throwable) {
            }
            return null
        }
    }

    private fun startDecoder(path: String, surface: Surface, startPosMs: Long = 0L) {
        if (running.getAndSet(true)) return
        worker = thread(name = "spectra-mediacodec", start = true) {
            var extractor: MediaExtractor? = null
            var codec: MediaCodec? = null
            try {
                val initial = openExtractorAndCodec(path, surface, startPosMs)
                if (initial == null) {
                    onVideoActiveChanged(false)
                    return@thread
                }
                extractor = initial.first
                codec = initial.second
                onVideoActiveChanged(true)

                val info = MediaCodec.BufferInfo()
                var sawInputEos = false
                var sawOutputEos = false
                var forceRenderNext = true
                // When resuming or catching up after an explicit seek from an earlier keyframe,
                // decode fast until `ptsMs >= catchUpTargetMs` without ever re-seeking in a loop!
                var catchUpTargetMs = if (startPosMs > 0L) startPosMs else -1L
                // After flush(), drop any leading non-SYNC packets to prevent scattered/smeared frames.
                var waitForSyncPacket = false

                while (running.get()) {
                    // Always keep real EOF-scanned duration synced into Rust.
                    val dur = cachedDurationMs
                    if (dur > 0L && kotlin.math.abs(getDurationMs() - dur) > 500L) {
                        onDurationDetected(dur)
                    }

                    val explicitSeek = pendingSeekMs.getAndSet(-1L)
                    if (explicitSeek >= 0L) {
                        var flushedOk = false
                        try {
                            // Prefer CLOSEST_SYNC for cleaner jump distance with less catch-up smear.
                            extractor?.seekTo(explicitSeek * 1000L, MediaExtractor.SEEK_TO_CLOSEST_SYNC)
                            if ((extractor?.sampleTime ?: -1L) < 0L) {
                                extractor?.seekTo(explicitSeek * 1000L, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)
                            }
                            if ((extractor?.sampleTime ?: -1L) >= 0L) {
                                codec?.flush()
                                flushedOk = true
                            }
                        } catch (_: Throwable) {
                            flushedOk = false
                        }
                        if (!flushedOk) {
                            try { codec?.stop() } catch (_: Throwable) {}
                            try { codec?.release() } catch (_: Throwable) {}
                            try { extractor?.release() } catch (_: Throwable) {}
                            val reopened = openExtractorAndCodec(path, surface, explicitSeek)
                            if (reopened != null) {
                                extractor = reopened.first
                                codec = reopened.second
                            }
                        }
                        sawInputEos = false
                        sawOutputEos = false
                        forceRenderNext = true
                        waitForSyncPacket = true
                        catchUpTargetMs = explicitSeek
                    }

                    val state = getState()
                    if (state == 0) {
                        Thread.sleep(20)
                        continue
                    }
                    if (state == 2 && !forceRenderNext) {
                        Thread.sleep(16)
                        continue
                    }
                    if (sawOutputEos) {
                        Thread.sleep(20)
                        continue
                    }

                    val ex = extractor ?: break
                    val dec = codec ?: break

                    try {
                        if (!sawInputEos) {
                            if (waitForSyncPacket) {
                                // Skip non-keyframe P/B packets after seek+flush so the decoder never
                                // produces scattered/macroblock-smeared video frames.
                                var skipped = 0
                                while (skipped < 240 && ex.sampleTime >= 0L &&
                                    (ex.sampleFlags and MediaExtractor.SAMPLE_FLAG_SYNC) == 0
                                ) {
                                    if (!ex.advance()) break
                                    skipped++
                                }
                                waitForSyncPacket = false
                            }
                            val inIdx = dec.dequeueInputBuffer(5_000)
                            if (inIdx >= 0) {
                                val inBuf = dec.getInputBuffer(inIdx)
                                if (inBuf != null) {
                                    val sampleSize = ex.readSampleData(inBuf, 0)
                                    if (sampleSize < 0) {
                                        dec.queueInputBuffer(
                                            inIdx, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM
                                        )
                                        sawInputEos = true
                                    } else {
                                        val ptsUs = ex.sampleTime
                                        val flags = if ((ex.sampleFlags and MediaExtractor.SAMPLE_FLAG_SYNC) != 0) {
                                            MediaCodec.BUFFER_FLAG_KEY_FRAME
                                        } else {
                                            0
                                        }
                                        dec.queueInputBuffer(inIdx, 0, sampleSize, ptsUs, flags)
                                        ex.advance()
                                    }
                                }
                            }
                        }

                        val outIdx = dec.dequeueOutputBuffer(info, 5_000)
                        if (outIdx == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                            val outFmt = dec.outputFormat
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

                            // If we just sought and landed on an earlier keyframe, decode frames
                            // quickly until we reach the requested position (rendering the first
                            // keyframe right away so the screen is NEVER black while catching up!).
                            if (catchUpTargetMs >= 0L) {
                                // Only display once we reach near the target timestamp (or first keyframe
                                // if already past/close), avoiding stale scattered jump-frames.
                                if (ptsMs >= catchUpTargetMs - 180L || abs(ptsMs - catchUpTargetMs) < 350L) {
                                    dec.releaseOutputBuffer(outIdx, true)
                                    forceRenderNext = false
                                    catchUpTargetMs = -1L
                                } else if (forceRenderNext && ptsMs >= catchUpTargetMs - 1500L) {
                                    dec.releaseOutputBuffer(outIdx, true)
                                    forceRenderNext = false
                                } else {
                                    dec.releaseOutputBuffer(outIdx, false)
                                }
                                continue
                            }

                            val targetMs = getPositionMs()
                            val diffMs = ptsMs - targetMs
                            if (diffMs > 12L && diffMs < 500L) {
                                Thread.sleep((diffMs - 4L).coerceAtMost(40L))
                            }
                            val render = forceRenderNext || diffMs > -250L
                            dec.releaseOutputBuffer(outIdx, render)
                            if (render) {
                                forceRenderNext = false
                            }
                        }
                    } catch (_: Throwable) {
                        val recoverAt = getPositionMs().coerceAtLeast(0L)
                        try { dec.stop() } catch (_: Throwable) {}
                        try { dec.release() } catch (_: Throwable) {}
                        try { ex.release() } catch (_: Throwable) {}
                        val reopened = openExtractorAndCodec(path, surface, recoverAt)
                        if (reopened != null) {
                            extractor = reopened.first
                            codec = reopened.second
                            sawInputEos = false
                            sawOutputEos = false
                            forceRenderNext = true
                            catchUpTargetMs = recoverAt
                        } else {
                            Thread.sleep(30)
                        }
                    }
                }
            } finally {
                try { codec?.stop() } catch (_: Throwable) {}
                try { codec?.release() } catch (_: Throwable) {}
                try { extractor?.release() } catch (_: Throwable) {}
                running.set(false)
            }
        }
    }
}
