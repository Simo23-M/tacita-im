package im.tacita.app

import android.app.Activity
import android.content.Context
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal

/** Whether Android can recognise its owner, for example by a fingerprint. */
fun canRecognise(context: Context): Boolean {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return false
    val manager = context.getSystemService(BiometricManager::class.java) ?: return false
    val answer = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
        manager.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG)
    } else {
        @Suppress("DEPRECATION")
        manager.canAuthenticate()
    }
    return answer == BiometricManager.BIOMETRIC_SUCCESS
}

/** Asks for the owner, then calls [done] once with whether it was them. */
fun Activity.recognise(reason: String, done: (Boolean) -> Unit) {
    if (!canRecognise(this)) return done(false)
    val prompt = BiometricPrompt.Builder(this)
        .setTitle(reason)
        .setNegativeButton(getString(R.string.use_code), mainExecutor) { _, _ -> done(false) }
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
        prompt.setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_STRONG)
    }
    val answer = object : BiometricPrompt.AuthenticationCallback() {
        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) =
            done(true)

        // Also when they close the question, or fail too many times.
        override fun onAuthenticationError(code: Int, message: CharSequence) = done(false)
    }
    prompt.build().authenticate(CancellationSignal(), mainExecutor, answer)
}
