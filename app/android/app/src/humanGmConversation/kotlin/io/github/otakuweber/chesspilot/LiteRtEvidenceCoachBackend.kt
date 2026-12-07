package io.github.otakuweber.chesspilot

import com.google.ai.edge.litertlm.Backend
import com.google.ai.edge.litertlm.ConversationConfig
import com.google.ai.edge.litertlm.Engine
import com.google.ai.edge.litertlm.EngineConfig
import com.google.ai.edge.litertlm.SamplerConfig
import java.io.File
import java.util.concurrent.TimeUnit

/**
 * Optional CPU-only LiteRT-LM 0.16.1 adapter. Wire only in an explicit Android
 * build variant after licensing, packaging and device qualification. Loads a
 * pre-verified, privately provisioned model; never downloads or bundles one.
 * The provider thread owns this engine. Native calls can outlive cancellation:
 * the provider suppresses expired results and never blocks the chess engine.
 */
internal class LiteRtEvidenceCoachBackend(
    private val model: VerifiedCoachModel,
    private val cacheDirectory: File,
) : EvidenceCoachProvider.Backend {
    private var engine: Engine? = null
    private var inference: EvidenceCoachProvider.Inference? = null
    override fun lastInference() = inference
    private var initializationFailed = false

    private fun load(): Engine {
        check(!initializationFailed) { "Local Coach model initialization failed" }
        require(cacheDirectory.isDirectory || cacheDirectory.mkdirs()) { "No private model cache" }
        val candidate = Engine(
            EngineConfig(
                modelPath = model.file.path,
                backend = Backend.CPU(),
                maxNumTokens = 4096,
                cacheDir = cacheDirectory.path,
            ),
        )
        try {
            candidate.initialize()
        } catch (failure: Throwable) {
            initializationFailed = true
            runCatching { candidate.close() }
            throw failure
        }
        engine = candidate
        return candidate
    }

    override fun select(prompt: String, cancelled: () -> Boolean): String {
        inference = null
        if (cancelled()) return "[]"
        val cold = engine == null
        val loadStart = System.nanoTime()
        val active = engine ?: load()
        val initMs = if (cold) TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - loadStart) else null
        if (cancelled()) return "[]"
        // No previous model history, tools or thinking channels.
        val config = ConversationConfig(
            samplerConfig = SamplerConfig(topK = 1, topP = 1.0, temperature = 0.0),
            automaticToolCalling = false,
            channels = emptyList(),
            maxOutputToken = 24,
        )
        return active.createConversation(config).use {
            if (cancelled()) return "[]"
            val start = System.nanoTime()
            val output = it.sendMessage(prompt).toString()
            inference = EvidenceCoachProvider.Inference(initMs,
                TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - start))
            output
        }
    }

    override fun close() {
        val active = engine
        engine = null
        active?.close()
    }
}
