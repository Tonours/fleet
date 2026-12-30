package com.tonours.fleet.desktop

import android.Manifest
import android.app.Activity
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import com.google.android.gms.tasks.Task
import com.google.android.gms.tasks.Tasks
import com.google.firebase.FirebaseApp
import com.google.firebase.FirebaseOptions
import com.google.firebase.installations.FirebaseInstallations
import com.google.firebase.messaging.FirebaseMessaging
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.json.JSONObject

private const val NOTIFICATIONS = "notifications"
private const val FIREBASE = "firebase"

/** Asks the owner whether Fleet may alert them, then has Google deliver the messages of the computer. */
@TauriPlugin(permissions = [Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = NOTIFICATIONS)])
class AlertsPlugin(private val context: Activity) : Plugin(context) {
  private val worker = Executors.newSingleThreadExecutor()
  private val kept = Alerts.kept(context)

  /** Asks once. Android knows whether the owner said no, to the question or in its settings. */
  @Command
  fun register(invoke: Invoke) {
    val asks = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
      getPermissionState(NOTIFICATIONS) == PermissionState.PROMPT &&
      !context.shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS)
    if (asks) requestPermissionForAlias(NOTIFICATIONS, invoke, "answered") else answered(invoke)
  }

  @PermissionCallback
  fun answered(invoke: Invoke) = work(invoke) {
    if (Alerts.allowed(context) && hasGoogle()) {
      val firebase = invoke.getRawArgs()
      kept.edit().putString(FIREBASE, firebase).commit()
      start(firebase)
      await(FirebaseMessaging.getInstance().register())
      invoke.resolveObject(await(FirebaseInstallations.getInstance().id))
    } else {
      leave()
      invoke.resolve()
    }
  }

  @Command
  fun unregister(invoke: Invoke) = work(invoke) {
    leave()
    invoke.resolve()
  }

  /** The id that the former computer sends to ends at Google when the network allows: nobody waits for it. */
  @Command
  fun forget(invoke: Invoke) {
    val firebase = kept.getString(FIREBASE, null)
    Alerts.forget(context)
    invoke.resolve()
    if (firebase == null) return
    worker.execute {
      attempt {
        start(firebase)
        await(FirebaseInstallations.getInstance().delete())
      }
    }
  }

  /** Google hears nothing of a phone that never registered. A failure leaves it for the next start of Fleet. */
  private fun leave() = attempt {
    val firebase = kept.getString(FIREBASE, null) ?: return@attempt
    start(firebase)
    await(FirebaseMessaging.getInstance().unregister())
    kept.edit().remove(FIREBASE).commit()
  }

  /** Firebase takes one project for the life of a process. Another one waits for the next start of Fleet. */
  private fun start(firebase: String) {
    val given = JSONObject(firebase)
    val options = FirebaseOptions.Builder()
      .setProjectId(given.getString("project"))
      .setGcmSenderId(given.getString("sender"))
      .setApplicationId(given.getString("app"))
      .setApiKey(given.getString("key"))
      .build()
    val app = FirebaseApp.getApps(context).firstOrNull() ?: FirebaseApp.initializeApp(context, options)
    check(app.options == options)
  }

  private fun hasGoogle() = try {
    context.packageManager.getApplicationInfo("com.google.android.gms", 0).enabled
  } catch (_: PackageManager.NameNotFoundException) {
    false
  }

  private fun <T> await(task: Task<T>): T = Tasks.await(task, 1, TimeUnit.MINUTES)

  /** Google can take seconds, and commands start on the main thread. */
  private fun work(invoke: Invoke, step: () -> Unit) = worker.execute {
    if (!attempt(step)) invoke.reject("unavailable")
  }

  /** The log names what failed. A message of the library could have the id of the phone. */
  private fun attempt(step: () -> Unit) = try {
    step()
    true
  } catch (error: Exception) {
    val causes = generateSequence<Throwable>(error) { it.cause }
    Log.w("Fleet", "alerts: " + causes.joinToString(" < ") { it.javaClass.name })
    false
  }
}
