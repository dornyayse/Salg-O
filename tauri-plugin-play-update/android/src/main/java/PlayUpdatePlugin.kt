package hu.dornyayse.playupdate

import android.app.Activity
import android.os.Build
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.google.android.play.core.appupdate.AppUpdateManagerFactory
import com.google.android.play.core.appupdate.AppUpdateOptions
import com.google.android.play.core.install.model.AppUpdateType
import com.google.android.play.core.install.model.InstallStatus
import com.google.android.play.core.install.model.UpdateAvailability

/**
 * Google Play's flexible in-app update, for steel_app — see `src/lib.rs`.
 *
 * Play decides what "newer" means for this user, track included: an internal tester is offered
 * the internal build, everybody else production. The download runs in the background while the
 * app keeps working; installing restarts the app, so it waits for a press.
 */
@TauriPlugin
class PlayUpdatePlugin(private val activity: Activity) : Plugin(activity) {

    private val manager by lazy { AppUpdateManagerFactory.create(activity) }

    /** Only a copy Google Play installed can be updated by it; anything else answers so. */
    private fun fromPlay(): Boolean {
        val installer = try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                activity.packageManager.getInstallSourceInfo(activity.packageName).installingPackageName
            } else {
                @Suppress("DEPRECATION")
                activity.packageManager.getInstallerPackageName(activity.packageName)
            }
        } catch (e: Exception) {
            null
        }
        return installer == "com.android.vending"
    }

    @Command
    fun check(invoke: Invoke) {
        if (!fromPlay()) {
            invoke.resolve(JSObject().put("state", "not_from_play"))
            return
        }
        manager.appUpdateInfo
            .addOnSuccessListener { info ->
                val result = JSObject()
                when {
                    info.installStatus() == InstallStatus.DOWNLOADED -> result.put("state", "downloaded")
                    info.installStatus() == InstallStatus.DOWNLOADING ||
                        info.installStatus() == InstallStatus.PENDING -> {
                        result.put("state", "downloading")
                        result.put("downloaded_bytes", info.bytesDownloaded())
                        result.put("total_bytes", info.totalBytesToDownload())
                    }
                    info.updateAvailability() == UpdateAvailability.UPDATE_AVAILABLE &&
                        info.isUpdateTypeAllowed(AppUpdateType.FLEXIBLE) -> {
                        result.put("state", "available")
                        result.put("version_code", info.availableVersionCode())
                    }
                    else -> result.put("state", "current")
                }
                invoke.resolve(result)
            }
            .addOnFailureListener { e -> invoke.reject("Google Play did not answer: ${e.message}") }
    }

    /** Play's own sheet asks the person; on yes the download starts in the background. */
    @Command
    fun start(invoke: Invoke) {
        manager.appUpdateInfo
            .addOnSuccessListener { info ->
                if (info.updateAvailability() != UpdateAvailability.UPDATE_AVAILABLE) {
                    invoke.reject("no update is waiting")
                    return@addOnSuccessListener
                }
                activity.runOnUiThread {
                    manager.startUpdateFlow(
                        info,
                        activity,
                        AppUpdateOptions.newBuilder(AppUpdateType.FLEXIBLE).build(),
                    )
                        .addOnSuccessListener { code ->
                            invoke.resolve(JSObject().put("accepted", code == Activity.RESULT_OK))
                        }
                        .addOnFailureListener { e -> invoke.reject("could not start the update: ${e.message}") }
                }
            }
            .addOnFailureListener { e -> invoke.reject("Google Play did not answer: ${e.message}") }
    }

    /** Installs what was downloaded. Android stops and restarts the app; this never answers. */
    @Command
    fun complete(invoke: Invoke) {
        manager.completeUpdate()
            .addOnFailureListener { e -> invoke.reject("could not install the update: ${e.message}") }
    }
}
