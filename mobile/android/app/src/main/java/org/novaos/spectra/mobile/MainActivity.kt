package org.novaos.spectra.mobile

import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.ActivityInfo
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.PorterDuff
import android.graphics.Rect
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.net.Uri
import android.os.Bundle
import android.os.Process
import android.os.SystemClock
import android.provider.OpenableColumns
import android.view.Gravity
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread
import kotlin.math.abs

/**
 * Minimal Android host activity wrapping `spectra-mobile` via a SurfaceView render loop,
 * an AudioTrack Float32 PCM sink, touch forwarding, and Storage Access Framework file picking.
 */
class MainActivity : AppCompatActivity(), SurfaceHolder.Callback {

    private lateinit var native: SpectraNative
    private var handle: Long = 0L

    private lateinit var rootContainer: FrameLayout
    private lateinit var surfaceView: SurfaceView
    private lateinit var videoSurfaceView: SurfaceView
    private lateinit var moreButton: TextView
    private lateinit var moreMenuOverlay: FrameLayout
    private lateinit var unlockBarContainer: FrameLayout
    private lateinit var unlockThumb: TextView
    private lateinit var videoPlayer: AndroidVideoPlayer
    private val rendering = AtomicBoolean(false)

    // Persisted media state so minimizing/switching apps never loses the active video or timestamp.
    @Volatile
    private var currentMediaPath: String? = null
    private lateinit var prefs: SharedPreferences

    // VLC-style screen lock state: hides ALL menus/bars, freezes rotation, blocks touches except volume + swipe-to-unlock.
    @Volatile
    private var isScreenLocked: Boolean = false
    @Volatile
    private var areControlsVisible: Boolean = true
    private var thumbDownRawX = 0f
    private var thumbStartTx = 0f

    private val hideUnlockRunnable = Runnable {
        if (isScreenLocked && ::unlockBarContainer.isInitialized) {
            unlockBarContainer.animate().alpha(0.0f).setDuration(260).withEndAction {
                if (isScreenLocked) {
                    unlockBarContainer.visibility = View.GONE
                }
            }.start()
        }
    }

    private fun setSystemBarsHidden(hidden: Boolean) {
        val controller = WindowCompat.getInsetsController(window, window.decorView)
        if (hidden) {
            controller.systemBarsBehavior =
                WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            controller.hide(WindowInsetsCompat.Type.systemBars())
        } else {
            controller.show(WindowInsetsCompat.Type.systemBars())
        }
    }

    private fun setScreenLocked(locked: Boolean) {
        isScreenLocked = locked
        if (::moreMenuOverlay.isInitialized) {
            moreMenuOverlay.visibility = View.GONE
        }
        if (locked) {
            // True VLC Lock Mode: hide all menus/bars, hide system chrome, lock orientation.
            requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LOCKED
            if (handle != 0L) {
                native.setControlsVisible(handle, false)
                native.showOsd(handle, "Screen Locked — Only Volume Active")
            }
            setSystemBarsHidden(true)
            if (::moreButton.isInitialized) {
                moreButton.visibility = View.GONE
            }
            showUnlockBarTemporarily()
        } else {
            // Restore auto-rotation, menus, controls, and system bars.
            requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR
            if (handle != 0L) {
                native.setControlsVisible(handle, areControlsVisible)
                native.showOsd(handle, "Screen Unlocked")
            }
            setSystemBarsHidden(!areControlsVisible)
            if (::unlockBarContainer.isInitialized) {
                unlockBarContainer.removeCallbacks(hideUnlockRunnable)
                unlockBarContainer.animate().cancel()
                unlockBarContainer.visibility = View.GONE
            }
            if (::unlockThumb.isInitialized) {
                unlockThumb.translationX = 0f
            }
            if (::moreButton.isInitialized && handle != 0L && native.getState(handle) != 0) {
                moreButton.visibility = View.VISIBLE
            }
        }
    }

    private fun showUnlockBarTemporarily() {
        if (!::unlockBarContainer.isInitialized) return
        unlockBarContainer.animate().cancel()
        unlockBarContainer.visibility = View.VISIBLE
        unlockBarContainer.alpha = 1.0f
        if (::unlockThumb.isInitialized) {
            unlockThumb.translationX = 0f
        }
        unlockBarContainer.removeCallbacks(hideUnlockRunnable)
        unlockBarContainer.postDelayed(hideUnlockRunnable, 3200L)
    }

    private fun savePlaybackState() {
        val path = currentMediaPath ?: return
        if (!::prefs.isInitialized || handle == 0L) return
        val pos = native.getPositionMs(handle)
        prefs.edit()
            .putString(PREF_LAST_PATH, path)
            .putLong(PREF_LAST_POS_MS, pos)
            .apply()
    }

    private fun restoreLastMediaIfPresent() {
        if (!::prefs.isInitialized || handle == 0L) return
        val savedPath = prefs.getString(PREF_LAST_PATH, null) ?: return
        val savedPos = prefs.getLong(PREF_LAST_POS_MS, 0L).coerceAtLeast(0L)
        if (!File(savedPath).isFile) return
        currentMediaPath = savedPath
        native.openPath(handle, savedPath)
        if (savedPos > 0L) {
            native.seek(handle, savedPos)
        }
        native.pause(handle)
        videoPlayer.open(savedPath, savedPos)
    }

    private fun openMediaFile(path: String, startPosMs: Long = 0L) {
        currentMediaPath = path
        areControlsVisible = true
        native.openPath(handle, path)
        if (startPosMs > 0L) {
            native.seek(handle, startPosMs)
        }
        native.setControlsVisible(handle, true)
        videoPlayer.open(path, startPosMs)
        savePlaybackState()
    }

    @Volatile
    private var videoAspectW: Int = 16

    @Volatile
    private var videoAspectH: Int = 9

    /** Fits `videoSurfaceView` centered inside `rootContainer` with exact aspect ratio (VLC mobile behavior). */
    private fun applyVideoAspectLayout() {
        runOnUiThread {
            if (!::rootContainer.isInitialized || !::videoSurfaceView.isInitialized) return@runOnUiThread
            val cw = (rootContainer.width - rootContainer.paddingLeft - rootContainer.paddingRight).coerceAtLeast(1)
            val ch = (rootContainer.height - rootContainer.paddingTop - rootContainer.paddingBottom).coerceAtLeast(1)
            val vw = videoAspectW.coerceAtLeast(1).toFloat()
            val vh = videoAspectH.coerceAtLeast(1).toFloat()
            val containerRatio = cw.toFloat() / ch.toFloat()
            val videoRatio = vw / vh

            val (outW, outH) = if (videoRatio > containerRatio) {
                cw to (cw / videoRatio).toInt().coerceAtLeast(1)
            } else {
                (ch * videoRatio).toInt().coerceAtLeast(1) to ch
            }
            val lp = FrameLayout.LayoutParams(outW, outH, Gravity.CENTER)
            videoSurfaceView.layoutParams = lp
        }
    }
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

    // VLC-style touch gesture state (volume swipe on right, horizontal seek swipe, double-tap ±10s)
    private var downX = 0f
    private var downY = 0f
    private var downTimeMs = 0L
    private var gestureMode = GESTURE_NONE
    private var gestureStartVol = 1.0f
    private var gestureStartPosMs = 0L
    private var lastSeekTargetMs = -1L
    private var lastTapTimeMs = 0L
    private var lastTapX = 0f
    private var inVideoCanvas = false

    companion object {
        private const val GESTURE_NONE = 0
        private const val GESTURE_VOLUME = 1
        private const val GESTURE_SEEK = 2
        private const val PREFS_NAME = "spectra_playback_state"
        private const val PREF_LAST_PATH = "last_path"
        private const val PREF_LAST_POS_MS = "last_pos_ms"
    }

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
            openMediaFile(cachedPath)
        }

    private val openMultipleLauncher =
        registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris: List<Uri> ->
            if (uris.isEmpty()) return@registerForActivityResult
            val paths = uris.mapNotNull { copyUriToCache(it) }
            if (paths.isNotEmpty()) {
                currentMediaPath = paths.first()
                areControlsVisible = true
                native.openMultiplePaths(handle, paths.toTypedArray())
                native.setControlsVisible(handle, true)
                videoPlayer.open(paths.first())
                savePlaybackState()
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

        prefs = getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        native = SpectraNative()
        handle = native.createHandle()

        videoPlayer = AndroidVideoPlayer(
            getPositionMs = { if (handle != 0L) native.getPositionMs(handle) else 0L },
            getDurationMs = { if (handle != 0L) native.getDurationMs(handle) else 0L },
            getState = { if (handle != 0L) native.getState(handle) else 0 },
            onDurationDetected = { durMs ->
                if (handle != 0L && durMs > 0L) {
                    native.setDurationMs(handle, durMs)
                }
            },
            onVideoSizeChanged = { vw, vh ->
                if (vw > 0 && vh > 0) {
                    videoAspectW = vw
                    videoAspectH = vh
                    applyVideoAspectLayout()
                }
            },
            onVideoActiveChanged = { active ->
                if (handle != 0L) {
                    native.setExternalVideoSurface(handle, active)
                }
            },
        )

        val root = FrameLayout(this).apply {
            setBackgroundColor(android.graphics.Color.BLACK)
        }
        rootContainer = root
        root.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ ->
            applyVideoAspectLayout()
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
                FrameLayout.LayoutParams.MATCH_PARENT,
                Gravity.CENTER
            )
        )
        root.addView(
            surfaceView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )
        // Sleek VLC-style overlays:
        // 1) Compact "⋮" More button (opens dark side sheet with Lock screen & options)
        // 2) VLC-style bottom-center "SWIPE TO UNLOCK" slider pill shown only while locked
        buildVlcOverlays(root)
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

        if (intent?.data != null) {
            handleIncomingIntent(intent)
        } else {
            restoreLastMediaIfPresent()
        }
    }

    private fun buildVlcOverlays(root: FrameLayout) {
        val density = resources.displayMetrics.density
        val dp = { v: Float -> (v * density).toInt() }

        // 1. Compact translucent "⋮" More button (right edge, clean like VLC)
        moreButton = TextView(this).apply {
            text = "⋮"
            textSize = 20f
            setTypeface(null, Typeface.BOLD)
            setTextColor(android.graphics.Color.WHITE)
            gravity = Gravity.CENTER
            background = GradientDrawable().apply {
                shape = GradientDrawable.OVAL
                setColor(android.graphics.Color.argb(175, 15, 23, 42))
                setStroke(dp(1f).coerceAtLeast(1), android.graphics.Color.argb(130, 56, 189, 248))
            }
            elevation = dp(14f).toFloat()
            visibility = View.GONE
            setOnClickListener {
                moreMenuOverlay.visibility = View.VISIBLE
            }
        }
        val moreLp = FrameLayout.LayoutParams(dp(38f), dp(38f), Gravity.END or Gravity.CENTER_VERTICAL).apply {
            marginEnd = dp(10f)
        }
        root.addView(moreButton, moreLp)

        // 2. VLC-style dark right-side action sheet (Lock, Hide/Show menus, -10s, +10s)
        moreMenuOverlay = FrameLayout(this).apply {
            setBackgroundColor(android.graphics.Color.argb(95, 0, 0, 0))
            elevation = dp(24f).toFloat()
            visibility = View.GONE
            setOnClickListener { visibility = View.GONE }
        }
        val sheet = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(14f), dp(18f), dp(14f), dp(18f))
            background = GradientDrawable().apply {
                shape = GradientDrawable.RECTANGLE
                cornerRadii = floatArrayOf(
                    dp(16f).toFloat(), dp(16f).toFloat(),
                    0f, 0f,
                    0f, 0f,
                    dp(16f).toFloat(), dp(16f).toFloat()
                )
                setColor(android.graphics.Color.argb(242, 15, 23, 42))
                setStroke(dp(1f).coerceAtLeast(1), android.graphics.Color.argb(120, 56, 189, 248))
            }
            isClickable = true
        }
        fun addSheetItem(label: String, onClick: () -> Unit) {
            val row = TextView(this).apply {
                text = label
                textSize = 14f
                setTextColor(android.graphics.Color.WHITE)
                setPadding(dp(14f), dp(12f), dp(18f), dp(12f))
                setOnClickListener {
                    moreMenuOverlay.visibility = View.GONE
                    onClick()
                }
            }
            sheet.addView(row)
        }
        addSheetItem("🔒   Lock screen") {
            setScreenLocked(true)
        }
        addSheetItem("⛶   Toggle menus") {
            areControlsVisible = !areControlsVisible
            if (handle != 0L) {
                native.setControlsVisible(handle, areControlsVisible)
            }
            setSystemBarsHidden(!areControlsVisible)
        }
        addSheetItem("⏪   Jump back 10s") {
            if (handle != 0L) {
                native.seekRelative(handle, -10_000L)
                videoPlayer.seekTo(native.getPositionMs(handle))
            }
        }
        addSheetItem("⏩   Jump forward 10s") {
            if (handle != 0L) {
                native.seekRelative(handle, 10_000L)
                videoPlayer.seekTo(native.getPositionMs(handle))
            }
        }
        addSheetItem("✕   Close") {}

        val sheetLp = FrameLayout.LayoutParams(
            dp(220f),
            FrameLayout.LayoutParams.WRAP_CONTENT,
            Gravity.END or Gravity.CENTER_VERTICAL
        )
        moreMenuOverlay.addView(sheet, sheetLp)
        root.addView(
            moreMenuOverlay,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )

        // 3. VLC-style bottom-center "SWIPE TO UNLOCK" slider pill (visible only while locked)
        val pillW = dp(236f)
        val pillH = dp(48f)
        val thumbSize = dp(42f)
        val maxSlide = (pillW - thumbSize - dp(6f)).toFloat()

        unlockBarContainer = FrameLayout(this).apply {
            background = GradientDrawable().apply {
                shape = GradientDrawable.RECTANGLE
                cornerRadius = pillH / 2f
                setColor(android.graphics.Color.argb(215, 17, 24, 39))
                setStroke(dp(1f).coerceAtLeast(1), android.graphics.Color.argb(120, 255, 255, 255))
            }
            elevation = dp(28f).toFloat()
            visibility = View.GONE
        }
        val unlockLabel = TextView(this).apply {
            text = "SWIPE TO UNLOCK"
            textSize = 12f
            letterSpacing = 0.08f
            setTextColor(android.graphics.Color.argb(235, 255, 255, 255))
            gravity = Gravity.CENTER
            setPadding(thumbSize / 2, 0, dp(10f), 0)
        }
        unlockBarContainer.addView(
            unlockLabel,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )

        unlockThumb = TextView(this).apply {
            text = "🔒"
            textSize = 16f
            gravity = Gravity.CENTER
            background = GradientDrawable().apply {
                shape = GradientDrawable.OVAL
                setColor(android.graphics.Color.WHITE)
            }
            elevation = dp(4f).toFloat()
            setOnTouchListener { v, ev ->
                when (ev.actionMasked) {
                    MotionEvent.ACTION_DOWN -> {
                        thumbDownRawX = ev.rawX
                        thumbStartTx = v.translationX
                        unlockBarContainer.removeCallbacks(hideUnlockRunnable)
                        true
                    }
                    MotionEvent.ACTION_MOVE -> {
                        val dx = ev.rawX - thumbDownRawX
                        v.translationX = (thumbStartTx + dx).coerceIn(0f, maxSlide)
                        true
                    }
                    MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                        if (v.translationX >= maxSlide * 0.72f) {
                            setScreenLocked(false)
                        } else {
                            v.animate().translationX(0f).setDuration(180).start()
                            unlockBarContainer.postDelayed(hideUnlockRunnable, 3000L)
                        }
                        true
                    }
                    else -> false
                }
            }
        }
        val thumbLp = FrameLayout.LayoutParams(thumbSize, thumbSize, Gravity.START or Gravity.CENTER_VERTICAL).apply {
            marginStart = dp(3f)
        }
        unlockBarContainer.addView(unlockThumb, thumbLp)

        val unlockLp = FrameLayout.LayoutParams(pillW, pillH, Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL).apply {
            bottomMargin = dp(26f)
        }
        root.addView(unlockBarContainer, unlockLp)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handleIncomingIntent(intent)
    }

    override fun onResume() {
        super.onResume()
        startAudioLoop()
        val path = currentMediaPath
        if (path != null && handle != 0L && native.getState(handle) != 0) {
            val pos = native.getPositionMs(handle)
            videoPlayer.seekTo(pos)
        }
    }

    override fun onPause() {
        savePlaybackState()
        stopAudioLoop()
        if (handle != 0L) {
            native.pause(handle)
        }
        super.onPause()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        savePlaybackState()
        super.onSaveInstanceState(outState)
    }

    override fun onDestroy() {
        if (isScreenLocked) {
            requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR
        }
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

    private fun formatTimeMs(ms: Long): String {
        val total = (ms / 1000L).coerceAtLeast(0L)
        val s = total % 60
        val m = (total / 60) % 60
        val h = total / 3600
        return if (h > 0) String.format("%02d:%02d:%02d", h, m, s)
        else String.format("%02d:%02d", m, s)
    }

    private fun handleTouch(event: MotionEvent): Boolean {
        if (handle == 0L || surfaceWidth <= 0 || surfaceHeight <= 0) return false
        val rw = renderWidth.coerceAtLeast(1)
        val rh = renderHeight.coerceAtLeast(1)
        val lx = ((event.x * rw) / surfaceWidth).toInt().coerceIn(0, rw - 1)
        val ly = ((event.y * rh) / surfaceHeight).toInt().coerceIn(0, rh - 1)
        val now = SystemClock.elapsedRealtime()
        val isMediaPlaying = native.getState(handle) != 0

        // VLC-style Lock Mode: ONLY right-side vertical volume swipe is allowed.
        // All taps, menus, seekbar, horizontal seek swipes, double-taps, and orientation changes are blocked.
        if (isScreenLocked) {
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downX = event.x
                    downY = event.y
                    gestureMode = GESTURE_NONE
                    gestureStartVol = native.getVolume(handle)
                    showUnlockBarTemporarily()
                }
                MotionEvent.ACTION_MOVE -> {
                    val dx = event.x - downX
                    val dy = event.y - downY
                    val threshold = 16f * resources.displayMetrics.density
                    if (gestureMode == GESTURE_NONE && abs(dy) > threshold && abs(dy) > abs(dx) &&
                        downX > surfaceWidth * 0.5f
                    ) {
                        gestureMode = GESTURE_VOLUME
                    }
                    if (gestureMode == GESTURE_VOLUME) {
                        val delta = -(dy / (surfaceHeight * 0.65f)) * 2.0f
                        val newVol = (gestureStartVol + delta).coerceIn(0.0f, 2.0f)
                        native.setVolume(handle, newVol)
                        native.showOsd(handle, "Volume: ${(newVol * 100).toInt()}%")
                    }
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    gestureMode = GESTURE_NONE
                }
            }
            return true
        }

        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                downTimeMs = now
                gestureMode = GESTURE_NONE
                lastSeekTargetMs = -1L
                // Reserve top bar (0..68) and bottom bar (rh-84..rh) for normal button/seekbar taps.
                inVideoCanvas = isMediaPlaying && ly in 69 until (rh - 84)
                gestureStartVol = native.getVolume(handle)
                gestureStartPosMs = native.getPositionMs(handle)
                if (!inVideoCanvas) {
                    native.onTouchDown(handle, lx, ly, rw, rh)
                    val immediatePos = native.getPositionMs(handle)
                    if (abs(immediatePos - gestureStartPosMs) > 250L) {
                        videoPlayer.seekTo(immediatePos)
                    }
                    drainCommands()
                }
            }
            MotionEvent.ACTION_MOVE -> {
                if (inVideoCanvas) {
                    val dx = event.x - downX
                    val dy = event.y - downY
                    val threshold = 18f * resources.displayMetrics.density
                    if (gestureMode == GESTURE_NONE && (abs(dx) > threshold || abs(dy) > threshold)) {
                        gestureMode = if (abs(dy) > abs(dx) && downX > surfaceWidth * 0.5f) {
                            GESTURE_VOLUME
                        } else if (abs(dx) > abs(dy)) {
                            GESTURE_SEEK
                        } else {
                            GESTURE_NONE
                        }
                    }
                    when (gestureMode) {
                        GESTURE_VOLUME -> {
                            // Drag UP increases volume (0..200%), drag DOWN decreases volume.
                            val delta = -(dy / (surfaceHeight * 0.65f)) * 2.0f
                            val newVol = (gestureStartVol + delta).coerceIn(0.0f, 2.0f)
                            native.setVolume(handle, newVol)
                            native.showOsd(handle, "Volume: ${(newVol * 100).toInt()}%")
                        }
                        GESTURE_SEEK -> {
                            val dur = native.getDurationMs(handle)
                            val deltaMs = ((dx / surfaceWidth) * 90_000f).toLong()
                            val target = (gestureStartPosMs + deltaMs).let {
                                if (dur > 0L) it.coerceIn(0L, dur) else it.coerceAtLeast(0L)
                            }
                            lastSeekTargetMs = target
                            val label = if (dur > 0L) {
                                "Seek: ${formatTimeMs(target)} / ${formatTimeMs(dur)}"
                            } else {
                                "Seek: ${formatTimeMs(target)}"
                            }
                            native.showOsd(handle, label)
                        }
                    }
                } else {
                    native.onTouchMove(handle, lx, ly, true, rw, rh)
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                if (inVideoCanvas) {
                    when (gestureMode) {
                        GESTURE_SEEK -> {
                            if (lastSeekTargetMs >= 0L) {
                                native.seek(handle, lastSeekTargetMs)
                                videoPlayer.seekTo(lastSeekTargetMs)
                            }
                        }
                        GESTURE_NONE -> {
                            // Detect VLC-style double-tap left/right to skip ±10s; single tap passes to UI.
                            val tapWindow = 300L
                            val isDoubleTap = (now - lastTapTimeMs) < tapWindow &&
                                abs(event.x - lastTapX) < surfaceWidth * 0.25f
                            if (isDoubleTap) {
                                val deltaMs = if (event.x < surfaceWidth * 0.5f) -10_000L else 10_000L
                                native.seekRelative(handle, deltaMs)
                                val newPos = native.getPositionMs(handle)
                                videoPlayer.seekTo(newPos)
                                native.showOsd(
                                    handle,
                                    if (deltaMs < 0) "<< -10s (${formatTimeMs(newPos)})"
                                    else ">> +10s (${formatTimeMs(newPos)})"
                                )
                                lastTapTimeMs = 0L
                            } else {
                                lastTapTimeMs = now
                                lastTapX = event.x
                                native.onTouchDown(handle, lx, ly, rw, rh)
                                native.onTouchUp(handle)
                                drainCommands()
                            }
                        }
                    }
                } else {
                    // Sync hardware MediaCodec decoder immediately after dragging/clicking the seekbar.
                    val beforePos = gestureStartPosMs
                    native.onTouchUp(handle)
                    val afterPos = native.getPositionMs(handle)
                    if (abs(afterPos - beforePos) > 150L) {
                        videoPlayer.seekTo(afterPos)
                    }
                    drainCommands()
                }
                gestureMode = GESTURE_NONE
                inVideoCanvas = false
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

                // Show compact "⋮" More button automatically while media is playing/paused and unlocked.
                val playingOrPaused = native.getState(handle) != 0
                if (::moreButton.isInitialized) {
                    val desired = if (playingOrPaused && !isScreenLocked) View.VISIBLE else View.GONE
                    if (moreButton.visibility != desired) {
                        runOnUiThread {
                            moreButton.visibility = desired
                            if (!playingOrPaused && isScreenLocked) {
                                setScreenLocked(false)
                            }
                        }
                    }
                }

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
        openMediaFile(path)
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
