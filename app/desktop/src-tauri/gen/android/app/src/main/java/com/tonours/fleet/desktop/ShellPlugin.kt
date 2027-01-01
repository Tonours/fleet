package com.tonours.fleet.desktop

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.view.HapticFeedbackConstants
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import com.google.zxing.client.android.Intents
import com.journeyapps.barcodescanner.ScanOptions

@InvokeArg
class OpenArgs {
  lateinit var url: String
}

@InvokeArg
class VibrateArgs {
  var kind: String? = null
}

/** What the window asks of the phone besides its keys. */
@TauriPlugin
class ShellPlugin(private val context: Activity) : Plugin(context) {
  @Command
  fun model(invoke: Invoke) = invoke.resolveObject(Build.MODEL)

  @Command
  fun open(invoke: Invoke) {
    val url = Uri.parse(invoke.parseArgs(OpenArgs::class.java).url)
    context.applicationContext.startActivity(Intent(Intent.ACTION_VIEW, url).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    invoke.resolve()
  }

  /** Two vibrations only, and none when the system turned haptics off. */
  @Command
  fun vibrate(invoke: Invoke) {
    val effect = when (invoke.parseArgs(VibrateArgs::class.java).kind) {
      "long_press" -> HapticFeedbackConstants.LONG_PRESS
      "confirm" -> HapticFeedbackConstants.CONFIRM
      else -> return invoke.reject("invalid")
    }
    context.runOnUiThread {
      context.window?.decorView?.performHapticFeedback(effect)
      invoke.resolve()
    }
  }

  @Command
  fun scan(invoke: Invoke) {
    val scan = ScanOptions()
      .setDesiredBarcodeFormats(ScanOptions.QR_CODE)
      .setPrompt("")
      .setBeepEnabled(false)
      .addExtra(Intents.Scan.SHOW_MISSING_CAMERA_PERMISSION_DIALOG, false)
    startActivityForResult(invoke, scan.createScanIntent(context), "scanned")
  }

  @ActivityCallback
  fun scanned(invoke: Invoke, result: ActivityResult) {
    val text = result.data?.getStringExtra(Intents.Scan.RESULT)
    when {
      text != null -> invoke.resolveObject(text)
      result.data?.hasExtra(Intents.Scan.MISSING_CAMERA_PERMISSION) == true -> invoke.reject("refused")
      else -> invoke.resolve()
    }
  }
}
