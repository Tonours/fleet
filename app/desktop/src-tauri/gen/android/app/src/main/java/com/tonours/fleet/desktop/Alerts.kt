package com.tonours.fleet.desktop

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import java.io.File
import org.json.JSONObject

private const val CHANNEL = "waiting"
private const val WAITING = 1
private const val TEST = 2
private const val AT = "at"
private const val IDS = "ids"

/** Fleet opens because its owner tapped a notification. */
const val TAPPED = "com.tonours.fleet.desktop.TAPPED"

private class Host(val phone: String, val name: String)

/** The computer that this phone is paired with. The Rust side writes this file. */
private fun host(context: Context) = runCatching {
  val host = JSONObject(File(context.dataDir, "host.json").readText())
  Host(host.getString("phone"), host.getString("name"))
}.getOrNull()

/** The notifications of Fleet, and what the phone keeps for them. The window and the messages have a thread each. */
object Alerts {
  private var onScreen = false

  fun kept(context: Context): SharedPreferences = context.getSharedPreferences("alerts", Context.MODE_PRIVATE)

  private fun manager(context: Context) = context.getSystemService(NotificationManager::class.java).apply {
    createNotificationChannel(
      NotificationChannel(CHANNEL, "Demandes en attente", NotificationManager.IMPORTANCE_HIGH),
    )
  }

  /** The owner can refuse all of Fleet, or this only channel. */
  fun allowed(context: Context): Boolean {
    val manager = manager(context)
    return host(context) != null && manager.areNotificationsEnabled() &&
      manager.getNotificationChannel(CHANNEL).importance != NotificationManager.IMPORTANCE_NONE
  }

  /** Whether the owner taps a notification or opens Fleet by hand. */
  @Synchronized
  fun opened(context: Context) {
    onScreen = true
    manager(context).cancelAll()
  }

  @Synchronized
  fun left() {
    onScreen = false
  }

  @Synchronized
  fun forget(context: Context) {
    manager(context).cancelAll()
    kept(context).edit().remove(AT).remove(IDS).commit()
  }

  /** Shows first: a process that ends in between rings twice, and never keeps a request to itself. */
  @Synchronized
  fun receive(context: Context, message: Map<String, String>) {
    val host = host(context) ?: return
    val kept = kept(context)
    val before = Known(kept.getLong(AT, 0), splitIds(kept.getString(IDS, "")!!))
    val (known, alert) = before.after(message, host.phone, onScreen)
    val manager = manager(context)
    when (alert) {
      is Alert.Waiting ->
        if (alert.rings || manager.activeNotifications.any { it.id == WAITING }) {
          manager.notify(WAITING, notification(context, host, alert.text, alert.rings))
        }
      Alert.Over -> manager.cancel(WAITING)
      Alert.Test -> manager.notify(TEST, notification(context, host, "Les alertes arrivent sur ce téléphone.", true))
      null -> {}
    }
    if (known != before) kept.edit().putLong(AT, known.at).putString(IDS, known.ids.joinToString(" ")).commit()
  }

  private fun notification(context: Context, host: Host, text: String, rings: Boolean): Notification {
    val fleet = Intent(TAPPED, null, context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    return Notification.Builder(context, CHANNEL)
      .setSmallIcon(R.drawable.ic_alert)
      .setContentTitle("Fleet · ${host.name}")
      .setContentText(text)
      .setContentIntent(PendingIntent.getActivity(context, 0, fleet, PendingIntent.FLAG_IMMUTABLE))
      .setAutoCancel(true)
      .setOnlyAlertOnce(!rings)
      .build()
  }
}
