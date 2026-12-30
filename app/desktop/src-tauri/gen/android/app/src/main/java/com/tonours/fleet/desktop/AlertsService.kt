package com.tonours.fleet.desktop

import android.content.Intent
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage

/** What the computer sends, through Google. */
class AlertsService : FirebaseMessagingService() {
  /** Each of these has the library show the text, the picture and the link of a message by itself. Fleet shows none. */
  override fun handleIntent(intent: Intent) {
    intent.removeExtra("gcm.n.e")
    intent.removeExtra("gcm.notification.e")
    super.handleIntent(intent)
  }

  override fun onMessageReceived(message: RemoteMessage) = Alerts.receive(this, message.data)
}
