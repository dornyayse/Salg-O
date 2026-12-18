package hu.dornyayse.keeprunning

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import android.view.WindowManager
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/**
 * Starts and stops [RaceService] for steel_app, which calls it from Rust while this phone
 * holds a race — see `src/lib.rs`.
 *
 * Starting also keeps the screen on while the app is in front (a station's operator is looking
 * at it), asks once for the notification permission (Android 13+; the service runs without it,
 * its notification is only hidden) and once to be left out of battery optimisation, which is
 * what stops some makers' battery savers killing it anyway. A permission refused then is put
 * right from the race card, through [status] and [allowNotifications].
 */
@InvokeArg
class StartArgs {
    lateinit var title: String
    lateinit var text: String
}

@TauriPlugin
class KeepRunningPlugin(private val activity: Activity) : Plugin(activity) {

    companion object {
        private const val PREFS = "hu.dornyayse.keeprunning"
        private const val ASKED_BATTERY = "asked_battery"
        private const val ASKED_NOTIFICATIONS = "asked_notifications"
    }

    @Command
    fun start(invoke: Invoke) {
        val args = invoke.parseArgs(StartArgs::class.java)
        // Already running: show the notification again and renew the locks. Starting it again
        // instead would be refused while the app is in the background (Android 12+).
        RaceService.current?.let {
            it.refresh(args.title, args.text)
            invoke.resolve(JSObject())
            return
        }
        val intent = Intent(activity, RaceService::class.java)
            .putExtra(RaceService.EXTRA_TITLE, args.title)
            .putExtra(RaceService.EXTRA_TEXT, args.text)
        try {
            ContextCompat.startForegroundService(activity, intent)
        } catch (e: Exception) {
            // Android 12+ refuses from the background; steel_app tries again on its next tick.
            invoke.reject("could not start the race service: ${e.message}")
            return
        }
        activity.runOnUiThread {
            activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
        askOnce()
        invoke.resolve(JSObject())
    }

    @Command
    fun stop(invoke: Invoke) {
        activity.stopService(Intent(activity, RaceService::class.java))
        activity.runOnUiThread {
            activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
        invoke.resolve(JSObject())
    }

    /** Whether its notification can be seen, and whether a battery saver may still stop it. */
    @Command
    fun status(invoke: Invoke) {
        val power = activity.getSystemService(Context.POWER_SERVICE) as PowerManager
        invoke.resolve(
            JSObject()
                .put("running", RaceService.current != null)
                .put("notifications", notificationsShown())
                .put("battery_exempt", power.isIgnoringBatteryOptimizations(activity.packageName)),
        )
    }

    /**
     * Lets the notification be seen: Android's own question while it may still be asked, and
     * the app's notification settings once it may not (refused twice, or turned off there).
     */
    @Command
    fun allowNotifications(invoke: Invoke) {
        val prefs = activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val granted = Build.VERSION.SDK_INT < 33 ||
            ContextCompat.checkSelfPermission(activity, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
        val mayAsk = !granted && (
            !prefs.getBoolean(ASKED_NOTIFICATIONS, false) ||
                activity.shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS)
            )
        if (mayAsk) {
            askForNotifications(prefs)
            invoke.resolve(JSObject().put("opened", "prompt"))
            return
        }
        val blockedChannel = granted && NotificationManagerCompat.from(activity).areNotificationsEnabled()
        val intent = if (Build.VERSION.SDK_INT >= 26 && blockedChannel) {
            Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)
                .putExtra(Settings.EXTRA_CHANNEL_ID, RaceService.CHANNEL)
        } else if (Build.VERSION.SDK_INT >= 26) {
            Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)
        } else {
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${activity.packageName}"))
        }
        activity.runOnUiThread { activity.startActivity(intent) }
        invoke.resolve(JSObject().put("opened", "settings"))
    }

    /** Allowed for the app, and its race channel not turned off. */
    private fun notificationsShown(): Boolean {
        val manager = NotificationManagerCompat.from(activity)
        if (!manager.areNotificationsEnabled()) return false
        if (Build.VERSION.SDK_INT >= 26) {
            val channel = manager.getNotificationChannel(RaceService.CHANNEL)
            if (channel != null && channel.importance == android.app.NotificationManager.IMPORTANCE_NONE) return false
        }
        return true
    }

    /** On the UI thread: a permission request from elsewhere may never be shown. */
    private fun askForNotifications(prefs: android.content.SharedPreferences) {
        prefs.edit().putBoolean(ASKED_NOTIFICATIONS, true).apply()
        activity.runOnUiThread {
            activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 7301)
        }
    }

    /** The two questions, each asked once per installation, never again if declined. */
    private fun askOnce() {
        val prefs = activity.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(activity, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED &&
            !prefs.getBoolean(ASKED_NOTIFICATIONS, false)
        ) {
            askForNotifications(prefs)
            return
        }
        val power = activity.getSystemService(Context.POWER_SERVICE) as PowerManager
        if (!power.isIgnoringBatteryOptimizations(activity.packageName) && !prefs.getBoolean(ASKED_BATTERY, false)) {
            prefs.edit().putBoolean(ASKED_BATTERY, true).apply()
            activity.runOnUiThread {
                try {
                    activity.startActivity(
                        Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${activity.packageName}")),
                    )
                } catch (_: Exception) {
                    // A maker that removed the dialog. The notification still keeps it running.
                }
            }
        }
    }
}
