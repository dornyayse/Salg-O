package hu.dornyayse.keeprunning

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager

/**
 * The foreground service a phone runs while it holds a race: an ongoing notification, which is
 * Android's price for letting it run in the background, a partial wake lock so the processor
 * keeps serving with the screen off, and a Wi-Fi lock so the venue's devices can still reach it.
 *
 * Not sticky: steel's server starts with the app's activity, so a service brought back on its
 * own would be a notification over nothing.
 */
class RaceService : Service() {

    companion object {
        const val EXTRA_TITLE = "title"
        const val EXTRA_TEXT = "text"
        /**
         * Default importance with no sound: a low-importance channel shows no icon in the status
         * bar and sits folded under "Silent", which read as no notification at all. A channel's
         * importance cannot change once made, hence a new id; [OLD_CHANNEL] is removed.
         */
        const val CHANNEL = "race_running"
        private const val OLD_CHANNEL = "race"
        private const val NOTIFICATION_ID = 7301
        /** Renewed whenever steel_app starts or updates it; a lock nobody renews expires. */
        private const val LOCK_MS = 12L * 60 * 60 * 1000

        /** The running service, for [KeepRunningPlugin] to refresh rather than start again. */
        @Volatile
        var current: RaceService? = null
            private set
    }

    private var wake: PowerManager.WakeLock? = null
    private var wifi: WifiManager.WifiLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val title = intent?.getStringExtra(EXTRA_TITLE) ?: "Salg-O"
        val text = intent?.getStringExtra(EXTRA_TEXT) ?: ""
        val notification = notification(title, text)
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
        hold()
        current = this
        return START_NOT_STICKY
    }

    /**
     * Shows the notification again — Android 14 lets one be swiped away even from a foreground
     * service, and this is what says the phone is serving — and renews the locks. Called by
     * steel_app every minute, so neither lapses during a long day.
     */
    fun refresh(title: String, text: String) {
        val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        manager.notify(NOTIFICATION_ID, notification(title, text))
        hold()
    }

    override fun onDestroy() {
        current = null
        wake?.let { if (it.isHeld) it.release() }
        wifi?.let { if (it.isHeld) it.release() }
        wake = null
        wifi = null
        super.onDestroy()
    }

    private fun hold() {
        val power = getSystemService(Context.POWER_SERVICE) as PowerManager
        val w = wake ?: power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "steel:race").also {
            it.setReferenceCounted(false)
            wake = it
        }
        w.acquire(LOCK_MS)
        if (wifi == null) {
            val manager = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
            @Suppress("DEPRECATION")
            val mode = if (Build.VERSION.SDK_INT >= 29) WifiManager.WIFI_MODE_FULL_LOW_LATENCY else WifiManager.WIFI_MODE_FULL_HIGH_PERF
            wifi = manager.createWifiLock(mode, "steel:race").also {
                it.setReferenceCounted(false)
                it.acquire()
            }
        }
    }

    // An empty text is the usual "running the race" line, in the phone's language (res/values*).
    private fun notification(title: String, given: String): Notification {
        val text = given.ifEmpty { getString(R.string.race_running_text) }
        val manager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        // Created every time: for an existing channel Android only updates its name and
        // description, which is how a phone whose language changed sees the new ones.
        if (Build.VERSION.SDK_INT >= 26) {
            manager.deleteNotificationChannel(OLD_CHANNEL)
            manager.createNotificationChannel(
                NotificationChannel(CHANNEL, getString(R.string.race_channel_name), NotificationManager.IMPORTANCE_DEFAULT).apply {
                    description = getString(R.string.race_channel_description)
                    setSound(null, null)
                    enableVibration(false)
                    setShowBadge(false)
                },
            )
        }
        val open = packageManager.getLaunchIntentForPackage(packageName)?.let {
            PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        }
        val builder = if (Build.VERSION.SDK_INT >= 26) Notification.Builder(this, CHANNEL) else @Suppress("DEPRECATION") Notification.Builder(this)
        builder
            .setContentTitle(title)
            .setContentText(text)
            .setSmallIcon(R.drawable.ic_race_running)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_SERVICE)
            .setContentIntent(open)
        // Android 12+ may hold a foreground service's notification back for ten seconds.
        if (Build.VERSION.SDK_INT >= 31) builder.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
        return builder.build()
    }
}
