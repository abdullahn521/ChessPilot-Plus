package io.github.otakuweber.chesspilot

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.speech.tts.TextToSpeech
import java.util.Locale

/** Keeps speech and microphone callbacks scoped to one exact, confirmed position. */
internal class HumanGmVoiceState {
    internal data class Spoken(val identity: String, val text: String)

    private var identity: String? = null
    private var speech: Spoken? = null
    private var listenGeneration = 0L
    private var listening: Long? = null
    var muted: Boolean = true
        private set
    val isListening: Boolean get() = listening != null

    fun moveTo(next: String?): Boolean {
        if (identity == next) return false
        identity = next
        speech = null
        stopListening()
        return true
    }

    fun mute(enabled: Boolean) { muted = enabled }

    fun remember(position: String, text: String): Spoken? {
        val clean = text.trim().take(1000)
        return if (identity == position && clean.isNotEmpty()) {
            Spoken(position, clean).also { speech = it }
        } else null
    }

    fun replay(): Spoken? = speech?.takeIf(::maySpeak)

    fun maySpeak(candidate: Spoken): Boolean =
        !muted && !isListening && identity == candidate.identity && speech === candidate

    fun startListening(position: String): Long? {
        if (identity != position || isListening) return null
        return (++listenGeneration).also { listening = it }
    }

    fun finishListening(token: Long): Boolean {
        if (listening != token) return false
        stopListening()
        return true
    }

    fun stopListening() { listening = null }
}

/**
 * Optional controls for the disclosed Human GM coach. Main-thread only.
 *
 * The caller supplies an identity that changes on every confirmed position or
 * match change. Hide/close the panel, lose capture, Stop, or start a new game:
 * interrupt() or setContext(null) as appropriate, and close() on host teardown.
 *
 * For microphone access the host requests RECORD_AUDIO only on an explicit tap.
 * No audio files, continuous listening, network dictation or inferred questions.
 * The caller receives text for review; this class never sends it to the coach.
 */
internal class HumanGmVoice(
    context: Context,
    private val onSpeechUnavailable: () -> Unit = {},
) : AutoCloseable {
    private val app = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val state = HumanGmVoiceState()
    private var tts: TextToSpeech? = null
    private var recognizer: SpeechRecognizer? = null
    private var listenTimeout: Runnable? = null
    private var pending: HumanGmVoiceState.Spoken? = null
    private var ready = false
    private var unavailable = false
    private var closed = false
    private var utterance = 0L

    enum class SpeechResult { STARTED, INITIALISING, DISABLED, UNAVAILABLE, STALE }

    val isMuted get() = state.muted

    fun setContext(identity: String?) {
        assertMain()
        if (!closed && state.moveTo(identity?.takeIf(String::isNotBlank))) interrupt()
    }

    fun setMuted(muted: Boolean) {
        assertMain()
        if (closed) return
        state.mute(muted)
        if (muted) stopSpeech()
    }

    fun speak(positionIdentity: String, text: String): SpeechResult {
        assertMain()
        if (closed) return SpeechResult.UNAVAILABLE
        val spoken = state.remember(positionIdentity, text) ?: return SpeechResult.STALE
        return play(spoken)
    }

    fun replay(): SpeechResult {
        assertMain()
        if (closed) return SpeechResult.UNAVAILABLE
        return play(state.replay() ?: return SpeechResult.DISABLED)
    }

    private fun play(spoken: HumanGmVoiceState.Spoken): SpeechResult {
        if (!state.maySpeak(spoken)) return SpeechResult.DISABLED
        if (unavailable) return SpeechResult.UNAVAILABLE
        if (!ready) {
            pending = spoken
            if (tts == null) initialiseTts()
            return if (unavailable) SpeechResult.UNAVAILABLE else SpeechResult.INITIALISING
        }
        return if (runCatching {
            tts?.speak(spoken.text, TextToSpeech.QUEUE_FLUSH, null, "human-gm-${++utterance}")
        }.getOrNull() == TextToSpeech.SUCCESS) SpeechResult.STARTED else SpeechResult.UNAVAILABLE
    }

    private fun initialiseTts() {
        tts = runCatching {
            TextToSpeech(app) { status ->
                // The platform may report initialization before assignment above.
                main.post {
                    if (!closed) finishTtsInitialisation(status)
                }
            }
        }.getOrNull()
        if (tts == null) {
            unavailable = true
            pending = null
        }
    }

    private fun finishTtsInitialisation(status: Int) {
        // Refuse network-only or uninstalled voices rather than adding a dependency
        // on remote voice services or triggering an implicit download.
        val engine = tts
        val locales = listOf(Locale.getDefault(), Locale.UK, Locale.US)
        ready = status == TextToSpeech.SUCCESS && engine != null && runCatching {
            val voice = engine.voices.orEmpty()
                .filter { !it.isNetworkConnectionRequired &&
                    TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED !in it.features.orEmpty() &&
                    locales.any { locale -> locale.language == it.locale.language }
                }
                .maxWithOrNull(compareBy<android.speech.tts.Voice>(
                    { locales.indexOf(it.locale).let { rank -> if (rank < 0) -99 else -rank } },
                    { it.quality }, { it.name },
                ))
            voice != null && engine.setVoice(voice) == TextToSpeech.SUCCESS
        }.getOrDefault(false)
        unavailable = !ready
        val requested = pending
        pending = null
        if (requested != null && state.maySpeak(requested)) {
            if (!ready || play(requested) == SpeechResult.UNAVAILABLE) onSpeechUnavailable()
        }
    }

    /** One explicit dictation request; submit is always a separate UI action. */
    fun listen(positionIdentity: String, onResult: (String) -> Unit, onFailure: (String) -> Unit) {
        assertMain()
        if (closed) return
        if (app.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            onFailure("Microphone permission is needed. You can still type your question.")
            return
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S ||
            !runCatching { SpeechRecognizer.isOnDeviceRecognitionAvailable(app) }.getOrDefault(false)) {
            onFailure("On-device speech recognition is unavailable. Type your question instead.")
            return
        }
        val token = state.startListening(positionIdentity) ?: return
        stopSpeech()
        try {
            val listener = SpeechRecognizer.createOnDeviceSpeechRecognizer(app)
            recognizer = listener
            listener.setRecognitionListener(object : RecognitionListener {
                override fun onReadyForSpeech(params: Bundle?) = Unit
                override fun onBeginningOfSpeech() = Unit
                override fun onRmsChanged(rmsdB: Float) = Unit
                override fun onBufferReceived(buffer: ByteArray?) = Unit
                override fun onEndOfSpeech() = Unit
                override fun onPartialResults(partialResults: Bundle?) = Unit
                override fun onEvent(eventType: Int, params: Bundle?) = Unit
                override fun onError(error: Int) = deliver(token) {
                    onFailure(if (error == SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS) {
                        "Microphone permission was denied. You can still type."
                    } else "Could not transcribe on this device. Try again or type your question.")
                }
                override fun onResults(results: Bundle?) {
                    val question = results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                        ?.firstOrNull()?.trim()?.take(512).orEmpty()
                    deliver(token) {
                        if (question.isBlank()) onFailure("No question heard. Try again or type it.")
                        else onResult(question)
                    }
                }
            })
            val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE, Locale.getDefault().toLanguageTag())
                .putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
                .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, false)
                .putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
            listener.startListening(intent)
            val timeout = Runnable { deliver(token) { onFailure("Voice timed out. You can still type.") } }
            listenTimeout = timeout
            main.postDelayed(timeout, 12_000)
        } catch (_: RuntimeException) {
            deliver(token) { onFailure("On-device voice is unavailable. Type your question instead.") }
        }
    }

    private fun deliver(token: Long, callback: () -> Unit) {
        assertMain()
        if (closed || !state.finishListening(token)) return
        destroyRecognizer()
        callback()
    }

    fun interrupt() {
        assertMain()
        if (closed) return
        stopSpeech()
        state.stopListening()
        destroyRecognizer()
    }

    private fun stopSpeech() {
        pending = null
        runCatching { tts?.stop() }
    }

    private fun destroyRecognizer() {
        listenTimeout?.let(main::removeCallbacks)
        listenTimeout = null
        val listener = recognizer ?: return
        recognizer = null
        runCatching { listener.cancel() }
        runCatching { listener.destroy() }
    }

    override fun close() {
        assertMain()
        if (closed) return
        interrupt()
        closed = true
        state.moveTo(null)
        main.removeCallbacksAndMessages(null)
        runCatching { tts?.shutdown() }
        tts = null
    }

    private fun assertMain() {
        check(Looper.myLooper() == Looper.getMainLooper()) { "Human GM voice requires the main thread" }
    }
}
