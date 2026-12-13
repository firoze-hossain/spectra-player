package org.novaos.spectra.mobile

import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.PorterDuff
import android.graphics.Rect
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.net.Uri
import android.os.Bundle
import android.os.Process
import android.os.SystemClock
import android.provider.OpenableColumns
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.WindowManager
import android.widget.FrameLayout
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

/**
 * Minimal Android host activity wrapping `spectra-mobile` via a SurfaceView render loop,
 * an AudioTrack Float32 PCM sink, touch forwarding, and Storage Access Framework file picking.
 */
class MainActivity : AppCompatActivity(), SurfaceHolder.Callback {

    private lateinit var native: SpectraNative
    private var handle: Long = 0L

    private lateinit var surfaceView: SurfaceView
    private lateinit var videoSurfaceView: SurfaceView
    private lateinit var videoPlayer: AndroidVideoPlayer
    private val rendering = AtomicBoolean(false)
    private val audioRunning = AtomicBoolean(false)

    private var renderThread: Thread? = null
    private var audioThread: Thread? = null
    private var audioTrack: AudioTrack? = null

    @Volatile
    private var surfaceWidth: Int = 0

    @Volatile
    private var surfaceHeight: Int = 0

    @Volatile
    private var renderWidth: Int = 640

    @Volatile
    private var renderHeight: Int = 360

    /**
     * Computes a DPI-aware, aspect-locked logical render resolution so UI controls,
     * menus, and text remain comfortably touch-sized and fast (60 fps) on every
     * Android phone, compact screen, foldable, and tablet in portrait or landscape.
     */
    private fun updateRenderResolution(viewW: Int, viewH: Int) {
        surfaceWidth = viewW.coerceAtLeast(1)
        surfaceHeight = viewH.coerceAtLeast(1)
        val density = resources.displayMetrics.density.coerceAtLeast(1f)
        val dpW = surfaceWidth / density
        val dpH = surfaceHeight / density
        val targetMax = 960f
        val maxDp = maxOf(dpW, dpH).coerceAtLeast(1f)
        val scale = if (maxDp > targetMax) targetMax / maxDp else 1f
        renderWidth = (dpW * scale).toInt().coerceIn(320, 960)
        renderHeight = (dpH * scale).toInt().coerceIn(240, 960)
    }

    private val openMediaLauncher =
        registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
            uri ?: return@registerForActivityResult
            val cachedPath = copyUriToCache(uri) ?: return@registerForActivityResult
            native.openPath(handle, cachedPath)
            videoPlayer.open(cachedPath)
        }

    private val openMultipleLauncher =
        registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris: List<Uri> ->
            if (uris.isEmpty()) return@registerForActivityResult
            val paths = uris.mapNotNull { copyUriToCache(it) }
            if (paths.isNotEmpty()) {
                native.openMultiplePaths(handle, paths.toTypedArray())
                videoPlayer.open(paths.first())
            }
        }

    private val openSubtitleLauncher =
        registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
            uri ?: return@registerForActivityResult
            val cachedPath = copyUriToCache(uri) ?: return@registerForActivityResult
            native.loadSubtitle(handle, cachedPath)
        }

    private val savePlaylistLauncher =
        registerForActivityResult(ActivityResultContracts.CreateDocument("audio/x-mpegurl")) { uri: Uri? ->
            uri ?: return@registerForActivityResult
            val m3u = native.getPlaylistM3u8(handle)
            try {
                contentResolver.openOutputStream(uri)?.use { out ->
                    out.write(m3u.toByteArray(Charsets.UTF_8))
                }
                native.showOsd(handle, "Playlist saved (M3U8)")
            } catch (_: Throwable) {
                native.showOsd(handle, "Failed to save playlist")
            }
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)

        native = SpectraNative()
        handle = native.createHandle()

        videoPlayer = AndroidVideoPlayer(
            getPositionMs = { if (handle != 0L) native.getPositionMs(handle) else 0L },
            getState = { if (handle != 0L) native.getState(handle) else 0 },
            onVideoActiveChanged = { active ->
                if (handle != 0L) {
                    native.setExternalVideoSurface(handle, active)
                }
            },
        )

        val root = FrameLayout(this).apply {
            setBackgroundColor(android.graphics.Color.BLACK)
        }
        // Bottom layer: hardware-accelerated MediaCodec video Surface (H.264 High, HEVC, VP9, AV1)
        videoSurfaceView = SurfaceView(this).apply {
            holder.addCallback(object : SurfaceHolder.Callback {
                override fun surfaceCreated(holder: SurfaceHolder) {
                    videoPlayer.setSurface(holder.surface)
                }
                override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
                    videoPlayer.setSurface(holder.surface)
                }
                override fun surfaceDestroyed(holder: SurfaceHolder) {
                    videoPlayer.setSurface(null)
                }
            })
        }
        // Top layer: translucent Spectra UI overlay (menus, controls, subtitles, EQ, standby stage)
        surfaceView = SurfaceView(this).apply {
            setZOrderOnTop(true)
            holder.setFormat(PixelFormat.TRANSLUCENT)
            holder.addCallback(this@MainActivity)
            setOnTouchListener { _, event -> handleTouch(event) }
        }
        root.addView(
            videoSurfaceView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )
        root.addView(
            surfaceView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )
        // Respect Android 15 edge-to-edge status bar, navigation bar, and display cutout insets
        // in both portrait and landscape so system chrome never overlaps Spectra's UI.
        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val bars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
            )
            view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            insets
        }
        setContentView(root)

        handleIncomingIntent(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleIncomingIntent(intent)
    }

    override fun onResume() {
        super.onResume()
        startAudioLoop()
    }

    override fun onPause() {
        stopAudioLoop()
        if (handle != 0L) {
            native.pause(handle)
        }
        super.onPause()
    }

    override fun onDestroy() {
        videoPlayer.stop()
        stopRenderLoop()
        stopAudioLoop()
        if (handle != 0L) {
            native.destroyHandle(handle)
            handle = 0L
        }
        super.onDestroy()
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        val frame = holder.surfaceFrame
        updateRenderResolution(frame.width(), frame.height())
        startRenderLoop(holder)
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        updateRenderResolution(width, height)
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        stopRenderLoop()
    }

    private fun handleTouch(event: MotionEvent): Boolean {
        if (handle == 0L || surfaceWidth <= 0 || surfaceHeight <= 0) return false
        val rw = renderWidth.coerceAtLeast(1)
        val rh = renderHeight.coerceAtLeast(1)
        val x = ((event.x * rw) / surfaceWidth).toInt().coerceIn(0, rw - 1)
        val y = ((event.y * rh) / surfaceHeight).toInt().coerceIn(0, rh - 1)
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                native.onTouchDown(handle, x, y, rw, rh)
                drainCommands()
            }
            MotionEvent.ACTION_MOVE -> {
                native.onTouchMove(handle, x, y, true, rw, rh)
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                native.onTouchUp(handle)
                drainCommands()
            }
        }
        return true
    }

    private fun drainCommands() {
        while (handle != 0L) {
            val cmd = native.pollCommand(handle)
            if (cmd == SpectraNative.CMD_NONE) break
            runOnUiThread {
                when (cmd) {
                    SpectraNative.CMD_OPEN_FILE -> {
                        openMediaLauncher.launch(arrayOf("video/*", "audio/*"))
                    }
                    SpectraNative.CMD_OPEN_MULTIPLE -> {
                        openMultipleLauncher.launch(arrayOf("video/*", "audio/*"))
                    }
                    SpectraNative.CMD_OPEN_SUBTITLE -> {
                        openSubtitleLauncher.launch(arrayOf("*/*"))
                    }
                    SpectraNative.CMD_SAVE_PLAYLIST -> {
                        savePlaylistLauncher.launch("spectra_playlist.m3u8")
                    }
                    SpectraNative.CMD_PASTE_CLIPBOARD -> {
                        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                        val text = cm?.primaryClip?.getItemAt(0)?.coerceToText(this)?.toString()
                        if (!text.isNullOrBlank()) {
                            native.pasteText(handle, text)
                        }
                    }
                    SpectraNative.CMD_TAKE_SNAPSHOT -> {
                        native.takeSnapshot(handle)
                    }
                    SpectraNative.CMD_TOGGLE_FULLSCREEN -> {
                        val controller = WindowCompat.getInsetsController(window, window.decorView)
                        if (native.isFullscreen(handle)) {
                            controller.systemBarsBehavior =
                                WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                            controller.hide(WindowInsetsCompat.Type.systemBars())
                        } else {
                            controller.show(WindowInsetsCompat.Type.systemBars())
                        }
                    }
                    SpectraNative.CMD_CHECK_UPDATES -> {
                        native.showOsd(handle, "Check GitHub Releases for new Android APKs")
                    }
                    SpectraNative.CMD_QUIT_APP -> finish()
                }
            }
        }
    }

    private fun startRenderLoop(holder: SurfaceHolder) {
        if (rendering.getAndSet(true)) return
        renderThread = thread(name = "spectra-render", start = true) {
            var lastMs = SystemClock.elapsedRealtime()
            var pixelBuf = IntArray(0)
            var bitmap: Bitmap? = null
            var lastRw = 0
            var lastRh = 0
            val paint = Paint(Paint.FILTER_BITMAP_FLAG)

            while (rendering.get() && handle != 0L) {
                val nowMs = SystemClock.elapsedRealtime()
                val deltaMs = (nowMs - lastMs).coerceIn(1L, 100L)
                lastMs = nowMs

                val w = renderWidth.coerceAtLeast(1)
                val h = renderHeight.coerceAtLeast(1)
                val sw = surfaceWidth.coerceAtLeast(1)
                val sh = surfaceHeight.coerceAtLeast(1)
                val count = w * h

                if (pixelBuf.size != count || w != lastRw || h != lastRh) {
                    pixelBuf = IntArray(count)
                    bitmap?.recycle()
                    bitmap = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
                    lastRw = w
                    lastRh = h
                }

                native.renderFrame(handle, deltaMs, w, h, pixelBuf)
                drainCommands()

                val bmp = bitmap ?: continue
                bmp.setPixels(pixelBuf, 0, w, 0, 0, w, h)

                val canvas: Canvas? = try {
                    holder.lockCanvas()
                } catch (_: Throwable) {
                    null
                }
                if (canvas != null) {
                    try {
                        canvas.drawColor(android.graphics.Color.TRANSPARENT, PorterDuff.Mode.CLEAR)
                        canvas.drawBitmap(bmp, null, Rect(0, 0, sw, sh), paint)
                    } finally {
                        try {
                            holder.unlockCanvasAndPost(canvas)
                        } catch (_: Throwable) {
                        }
                    }
                }

                val frameElapsed = SystemClock.elapsedRealtime() - nowMs
                val sleepMs = 16L - frameElapsed
                if (sleepMs > 1L) {
                    try {
                        Thread.sleep(sleepMs)
                    } catch (_: InterruptedException) {
                        break
                    }
                }
            }
            bitmap?.recycle()
        }
    }

    private fun stopRenderLoop() {
        rendering.set(false)
        renderThread?.interrupt()
        renderThread?.join(500)
        renderThread = null
    }

    private fun startAudioLoop() {
        if (audioRunning.getAndSet(true)) return
        val sampleRate = 48000
        val channelConfig = AudioFormat.CHANNEL_OUT_STEREO
        val encoding = AudioFormat.ENCODING_PCM_FLOAT
        val minBuf = AudioTrack.getMinBufferSize(sampleRate, channelConfig, encoding)
            .coerceAtLeast(8192)

        val track = AudioTrack.Builder()
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                    .build()
            )
            .setAudioFormat(
                AudioFormat.Builder()
                    .setSampleRate(sampleRate)
                    .setChannelMask(channelConfig)
                    .setEncoding(encoding)
                    .build()
            )
            .setBufferSizeInBytes(minBuf * 4)
            .setTransferMode(AudioTrack.MODE_STREAM)
            .build()

        audioTrack = track
        track.play()

        audioThread = thread(name = "spectra-audio", start = true) {
            Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO)
            val pcmBuf = FloatArray(1024 * 2) // 1024 stereo frames per pull
            while (audioRunning.get() && handle != 0L) {
                native.pullAudio(handle, pcmBuf)
                track.write(pcmBuf, 0, pcmBuf.size, AudioTrack.WRITE_BLOCKING)
            }
        }
    }

    private fun stopAudioLoop() {
        audioRunning.set(false)
        audioThread?.interrupt()
        audioThread?.join(500)
        audioThread = null
        audioTrack?.let {
            try {
                it.pause()
                it.flush()
                it.release()
            } catch (_: Throwable) {
            }
        }
        audioTrack = null
    }

    private fun handleIncomingIntent(intent: Intent?) {
        val uri = intent?.data ?: return
        val path = copyUriToCache(uri) ?: return
        native.openPath(handle, path)
        videoPlayer.open(path)
    }

    private fun copyUriToCache(uri: Uri): String? {
        if (uri.scheme == "file") {
            return uri.path
        }
        val displayName = resolveDisplayName(uri) ?: "media_input"
        val outFile = File(cacheDir, displayName)
        return try {
            contentResolver.openInputStream(uri)?.use { input ->
                outFile.outputStream().use { output ->
                    input.copyTo(output)
                }
            } ?: return null
            outFile.absolutePath
        } catch (_: Throwable) {
            null
        }
    }

    private fun resolveDisplayName(uri: Uri): String? {
        return contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { cursor ->
                if (cursor.moveToFirst()) cursor.getString(0) else null
            }
    }
}
