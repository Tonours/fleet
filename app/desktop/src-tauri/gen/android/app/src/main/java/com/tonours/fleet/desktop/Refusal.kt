package com.tonours.fleet.desktop

import android.hardware.biometrics.BiometricPrompt
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.UserNotAuthenticatedException
import java.security.UnrecoverableKeyException

const val CANCELED = "canceled"
private const val INVALIDATED = "invalidated"
private const val LOCKED = "locked"
private const val UNAVAILABLE = "unavailable"

/** Why the Keystore gives no signature, in the words of `SignFailure`. A lost key fails without a cause. */
fun refusal(error: Exception, deviceLocked: Boolean) = when {
  error is KeyPermanentlyInvalidatedException -> INVALIDATED
  error is UnrecoverableKeyException && error.cause == null -> INVALIDATED
  error is UserNotAuthenticatedException || deviceLocked -> LOCKED
  else -> UNAVAILABLE
}

/** Why the prompt closed without a fingerprint. */
fun refusal(code: Int) = when (code) {
  BiometricPrompt.BIOMETRIC_ERROR_CANCELED,
  BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED,
  BiometricPrompt.BIOMETRIC_ERROR_TIMEOUT -> CANCELED
  BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT,
  BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT_PERMANENT -> LOCKED
  else -> UNAVAILABLE
}
