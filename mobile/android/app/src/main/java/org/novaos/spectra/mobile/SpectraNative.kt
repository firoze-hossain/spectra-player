package org.novaos.spectra.mobile

/**
 * JNI bridge to the Rust `spectra-mobile` crate (`libspectra_mobile.so`).
 */
class SpectraNative {
    companion object {
        init {
            System.loadLibrary("spectra_mobile")
        }

        // Command codes matching `spectra_mobile::command_to_code`
        const val CMD_NONE = 0
        const val CMD_OPEN_FILE = 1
        const val CMD_OPEN_MULTIPLE = 2
        const val CMD_OPEN_DIRECTORY = 3
        const val CMD_OPEN_SUBTITLE = 4
        const val CMD_SAVE_PLAYLIST = 5
        const val CMD_PASTE_CLIPBOARD = 6
        const val CMD_TAKE_SNAPSHOT = 7
        const val CMD_TOGGLE_FULLSCREEN = 8
        const val CMD_CHECK_UPDATES = 9
        const val CMD_INSTALL_UPDATE = 10
        const val CMD_RESTART_APP = 11
        const val CMD_QUIT_APP = 12
        const val CMD_OPEN_MORE_MENU = 13
    }

    external fun createHandle(): Long
    external fun destroyHandle(handle: Long)
    external fun openPath(handle: Long, path: String)
    external fun openMultiplePaths(handle: Long, paths: Array<String>)
    external fun openDirectory(handle: Long, path: String)
    external fun loadSubtitle(handle: Long, path: String): Boolean
    external fun savePlaylist(handle: Long, path: String): Boolean
    external fun getPlaylistM3u8(handle: Long): String
    external fun takeSnapshot(handle: Long): Boolean
    external fun pasteText(handle: Long, text: String)
    external fun showOsd(handle: Long, msg: String)
    external fun isFullscreen(handle: Long): Boolean
    external fun setExternalVideoSurface(handle: Long, active: Boolean)
    external fun setControlsVisible(handle: Long, visible: Boolean)
    external fun setDurationMs(handle: Long, durationMs: Long)
    external fun getVolume(handle: Long): Float
    external fun seekRelative(handle: Long, deltaMs: Long)
    external fun nextTrack(handle: Long)
    external fun previousTrack(handle: Long)
    external fun play(handle: Long)
    external fun pause(handle: Long)
    external fun togglePlay(handle: Long)
    external fun stop(handle: Long)
    external fun seek(handle: Long, targetMs: Long)
    external fun setVolume(handle: Long, volume: Float)
    external fun onTouchDown(handle: Long, x: Int, y: Int, width: Int, height: Int): Boolean
    external fun onTouchMove(handle: Long, x: Int, y: Int, isDown: Boolean, width: Int, height: Int)
    external fun onTouchUp(handle: Long)
    external fun pollCommand(handle: Long): Int
    external fun renderFrame(handle: Long, deltaMs: Long, width: Int, height: Int, argbOut: IntArray)
    external fun pullAudio(handle: Long, pcmOut: FloatArray)
    external fun getPositionMs(handle: Long): Long
    external fun getDurationMs(handle: Long): Long
    external fun getState(handle: Long): Int
    external fun getVersion(): String
}
