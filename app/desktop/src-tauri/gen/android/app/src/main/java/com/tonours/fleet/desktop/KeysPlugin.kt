package com.tonours.fleet.desktop

import android.app.Activity
import android.app.KeyguardManager
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG
import android.hardware.biometrics.BiometricPrompt
import android.os.CancellationSignal
import android.os.Handler
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import androidx.appcompat.app.AppCompatActivity
import androidx.lifecycle.Lifecycle
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import app.tauri.plugin.PluginManager
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.ProviderException
import java.security.Signature
import java.security.spec.ECGenParameterSpec
import java.util.concurrent.Executors

private const val STORE = "AndroidKeyStore"
private const val EVERYDAY = "everyday"
private const val DECISION = "decision"

/** Rust gives up two minutes after it starts the login, so a later finger must not sign. */
private const val PATIENCE_MS = 90_000L

@InvokeArg
class PublicKeyArgs {
  lateinit var key: String
  var make = false
}

@InvokeArg
class SignArgs {
  lateinit var key: String
  lateinit var data: ByteArray
  lateinit var reason: String
}

/** The two keys of the phone. The private ones never leave the Android Keystore. */
@TauriPlugin
class KeysPlugin(private val context: Activity) : Plugin(context) {
  private val store = KeyStore.getInstance(STORE).apply { load(null) }
  private val worker = Executors.newSingleThreadExecutor()
  private var giveUp = {}

  @Command
  fun publicKey(invoke: Invoke) {
    val args = invoke.parseArgs(PublicKeyArgs::class.java)
    work(invoke) {
      if (args.make && !store.containsAlias(args.key)) make(args.key)
      val certificate = store.getCertificate(args.key) ?: throw KeyPermanentlyInvalidatedException()
      invoke.resolveBytes(certificate.publicKey.encoded.takeLast(65))
    }
  }

  @Command
  fun sign(invoke: Invoke) {
    val args = invoke.parseArgs(SignArgs::class.java)
    work(invoke) {
      val key = store.getKey(args.key, null) ?: throw KeyPermanentlyInvalidatedException()
      val signature = Signature.getInstance("SHA256withECDSA")
      signature.initSign(key as PrivateKey)
      if (args.key == EVERYDAY) finish(invoke, args, signature) else confirm(invoke, args, signature)
    }
  }

  @Command
  fun forget(invoke: Invoke) {
    work(invoke) {
      store.deleteEntry(EVERYDAY)
      store.deleteEntry(DECISION)
      invoke.resolve()
    }
  }

  /** The prompt may stay silent once the phone shows something else. */
  override fun onStop(activity: AppCompatActivity) = giveUp()

  /** The fingerprint opens this signature only. */
  private fun confirm(invoke: Invoke, args: SignArgs, signature: Signature) {
    context.mainExecutor.execute {
      attempt(invoke) {
        val activity = PluginManager.activity
        if (activity?.lifecycle?.currentState != Lifecycle.State.RESUMED) {
          invoke.reject(CANCELED)
          return@attempt
        }
        val signal = CancellationSignal()
        val answer = object : BiometricPrompt.AuthenticationCallback() {
          override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
            giveUp = {}
            work(invoke) { finish(invoke, args, signature) }
          }

          override fun onAuthenticationError(code: Int, message: CharSequence?) {
            invoke.reject(refusal(code))
          }
        }
        BiometricPrompt.Builder(activity)
          .setTitle("Confirme ta décision")
          .setDescription(args.reason)
          .setAllowedAuthenticators(BIOMETRIC_STRONG)
          .setNegativeButton("Annuler", activity.mainExecutor) { _, _ -> invoke.reject(CANCELED) }
          .build()
          .authenticate(BiometricPrompt.CryptoObject(signature), signal, activity.mainExecutor, answer)
        val close = {
          signal.cancel()
          invoke.reject(CANCELED)
        }
        giveUp = close
        Handler(context.mainLooper).postDelayed({ if (giveUp === close) close() }, PATIENCE_MS)
      }
    }
  }

  private fun finish(invoke: Invoke, args: SignArgs, signature: Signature) {
    signature.update(args.data)
    invoke.resolveBytes(signature.sign().asList())
  }

  private fun make(key: String) {
    try {
      generate(key, strongBox = true)
    } catch (_: ProviderException) {
      generate(key, strongBox = false)
    }
  }

  private fun generate(key: String, strongBox: Boolean) {
    val spec = KeyGenParameterSpec.Builder(key, KeyProperties.PURPOSE_SIGN)
      .setAlgorithmParameterSpec(ECGenParameterSpec("secp256r1"))
      .setDigests(KeyProperties.DIGEST_SHA256)
      .setIsStrongBoxBacked(strongBox)
    if (key == EVERYDAY) {
      spec.setUnlockedDeviceRequired(true)
    } else {
      spec.setUserAuthenticationRequired(true)
        .setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
        .setInvalidatedByBiometricEnrollment(true)
    }
    val generator = KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_EC, STORE)
    generator.initialize(spec.build())
    generator.generateKeyPair()
  }

  /** The Keystore can take seconds, and commands start on the main thread. */
  private fun work(invoke: Invoke, step: () -> Unit) = worker.execute { attempt(invoke, step) }

  private fun attempt(invoke: Invoke, step: () -> Unit) {
    try {
      step()
    } catch (error: Exception) {
      invoke.reject(refusal(error, context.getSystemService(KeyguardManager::class.java).isDeviceLocked))
    }
  }

  private fun Invoke.resolveBytes(bytes: List<Byte>) = resolveObject(bytes.map { it.toInt() and 0xff })
}
