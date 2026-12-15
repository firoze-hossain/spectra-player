package org.novaos.spectra.mobile

import android.app.Service
import android.content.Context
import android.content.Intent
import android.os.IBinder

/**
 * Lightweight lifecycle helper service whose `onTaskRemoved` fires ONLY when the user
 * explicitly closes / swipes Spectra away from Android Recents (NOT when minimizing or
 * switching to another app). Clears saved playback state on full close so fresh launches
 * start cleanly on Standby while minimizing always preserves the active video & position.
 */
class SpectraTaskService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        return START_NOT_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        getSharedPreferences(MainActivity.PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .clear()
            .apply()
        stopSelf()
        super.onTaskRemoved(rootIntent)
    }
}
