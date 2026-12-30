package com.tonours.fleet.desktop

import android.hardware.biometrics.BiometricPrompt
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.UserNotAuthenticatedException
import java.security.InvalidKeyException
import java.security.ProviderException
import java.security.UnrecoverableKeyException
import org.junit.Assert.assertEquals
import org.junit.Test

class RefusalTest {
  @Test
  fun theKeystoreSaysWhyItGivesNoSignature() {
    assertEquals("invalidated", refusal(KeyPermanentlyInvalidatedException(), deviceLocked = true))
    assertEquals("invalidated", refusal(UnrecoverableKeyException(), deviceLocked = false))
    assertEquals("locked", refusal(UserNotAuthenticatedException(), deviceLocked = false))
    assertEquals("locked", refusal(InvalidKeyException(), deviceLocked = true))
    assertEquals("unavailable", refusal(ProviderException(), deviceLocked = false))
    val unread = UnrecoverableKeyException().apply { initCause(ProviderException()) }
    assertEquals("unavailable", refusal(unread, deviceLocked = false))
  }

  @Test
  fun thePromptSaysWhyItClosed() {
    assertEquals("canceled", refusal(BiometricPrompt.BIOMETRIC_ERROR_CANCELED))
    assertEquals("canceled", refusal(BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED))
    assertEquals("canceled", refusal(BiometricPrompt.BIOMETRIC_ERROR_TIMEOUT))
    assertEquals("locked", refusal(BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT))
    assertEquals("locked", refusal(BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT_PERMANENT))
    assertEquals("unavailable", refusal(BiometricPrompt.BIOMETRIC_ERROR_HW_UNAVAILABLE))
  }
}
