package io.github.otakuweber.chesspilot

import android.content.Context
import org.json.JSONObject
import java.io.File

/** Process owner survives Activity recreation; process death always starts stopped. */
object PilotRuntime {
    @Volatile private var session: Long? = null
    @Volatile private var closing = false
    @Volatile var captureEpoch = 0L
        private set
    @Volatile var platformError: String? = null
    @Volatile private var loggingError: String? = null
    @Volatile var dashboardVisible = false
    @Volatile var enginePanelRequest = 0
    private var initialization = JSONObject()
    private var pending: PendingCommand? = null

    internal data class BoardIdentity(
        val generation: Long, val epoch: Long, val revision: Long, val position: String?,
    ) {
        companion object {
            fun from(state: JSONObject): BoardIdentity? {
                val capture = state.optJSONObject("capture_identity") ?: return null
                return BoardIdentity(
                    state.getLong("generation"), capture.getLong("epoch"), capture.getLong("revision"),
                    state.optString("confirmed_fen").takeUnless { state.isNull("confirmed_fen") },
                )
            }
        }
    }

    private data class PendingCommand(val session: Long, val identity: BoardIdentity, val name: String, val values: JSONObject)

    @Synchronized internal fun sessionId(): Long? = session.takeUnless { closing }

    @Synchronized internal fun commandFor(id: Long, name: String, values: JSONObject = JSONObject()): JSONObject? {
        if (closing || session != id) return null
        if (name == "human_gm_live_coach") {
            check(BuildConfig.HUMAN_GM_PREVIEW) { "Live Coach is unavailable" }
            values.put("stockfish_path", initialization.getString("engine_path"))
            values.put("stockfish_directory", initialization.getString("engine_working_directory"))
        }
        return command(name, values)
    }

    @Synchronized internal fun requestFor(id: Long, name: String, values: JSONObject): String? {
        if (closing || session != id) return null
        check(name !in setOf("open", "close", "authorize_game", "auto_scan", "capture_lost",
            "configure_diagnostics", "overlay_surfaces", "human_gm_live_coach")) { "Android owns this session action" }
        if (name.startsWith("human_gm_")) {
            check(BuildConfig.HUMAN_GM_PREVIEW) { "Human GM preview is not enabled" }
            if (name == "human_gm_start") {
                check(captureEpoch == 0L) { "Stop screen sharing before opening a Human GM match ledger" }
                values.put("model_directory", initialization.getString("human_gm_directory"))
                values.put("runtime_path", initialization.getString("runtime_path"))
            }
            if (name == "human_gm_assess") {
                check(captureEpoch == 0L) { "End screen sharing before reviewing moves" }
                values.put("stockfish_path", initialization.getString("engine_path"))
                values.put("stockfish_directory", initialization.getString("engine_working_directory"))
            }
        }
        return action(name, values).toString()
    }

    @Synchronized fun action(name: String, values: JSONObject = JSONObject()): JSONObject {
        val id = checkNotNull(sessionId()) { "Open PlyNova before issuing commands" }
        if (name == "stop" || name == "set_auto" && !values.optBoolean("enabled")) {
            clearQueuedActions()
            return command("stop")
        }
        if (name in setOf("play", "set_auto", "new_game", "scan_board", "reload_auto", "calibrate_board",
                "confirm_restart", "dismiss_restart")) {
            PilotTouchService.current?.cancelDelayedScan()
            val state = command("status").getJSONObject("state")
            if (state.optString("operation") == "recognition_auto") {
                val stopped = command("stop")
                val identity = BoardIdentity.from(stopped.getJSONObject("state"))
                    ?: error("Screen sharing ended")
                pending = PendingCommand(id, identity, name, JSONObject(values.toString()))
                return stopped
            }
            val queue = pending
            if (queue != null && state.optBoolean("busy")) {
                if (queue.identity != BoardIdentity.from(state)) {
                    pending = null
                    error("Board changed; try the action again")
                }
                pending = PendingCommand(id, queue.identity, name, JSONObject(values.toString()))
                return JSONObject().put("state", state)
            }
            pending = null
        }
        return command(name, values)
    }

    @Synchronized internal fun drainPending(): Boolean {
        val work = pending ?: return false
        if (work.session != sessionId()) {
            pending = null
            return true
        }
        val state = command("status").getJSONObject("state")
        if (state.optBoolean("busy")) return true
        pending = null
        if (work.identity == BoardIdentity.from(state) &&
            state.optBoolean("capture_ready") && state.optBoolean("authorized_game")) {
            runCatching { command(work.name, work.values) }
                .onFailure { android.util.Log.w("PlyNova", "Queued ${work.name}: ${it.message}") }
        } else {
            android.util.Log.i("PlyNova", "Queued ${work.name} superseded by a board, capture, or session change")
        }
        return true
    }

    private fun clearQueuedActions() {
        pending = null
        PilotTouchService.current?.cancelDelayedScan()
    }

    @Synchronized fun connect(context: Context): String {
        check(!closing) { "PlyNova is stopping. Open it again in a moment." }
        if (session == null) {
            // App-private storage is provided explicitly; Android has no desktop HOME/XDG root.
            val logging=JSONObject(PlatformBridge.request(JSONObject().put("command","configure_diagnostics")
                .put("log_dir",File(context.filesDir,"logs").absolutePath).toString()))
            loggingError = if (logging.optBoolean("ok")) null else logging.optString("error")
            val directory = File(context.filesDir, "native").apply { mkdirs() }
            val stableReady = runCatching {
                installPackagedAsset(File(directory, "nn-1a298aa575a0.nnue"),
                    "1a298aa575a085434d29027978dc36867fe9c5bcea9376654b7a8eba1e52dfc2") {
                    context.assets.open("networks/nn-1a298aa575a0.nnue")
                }
            }.onFailure { android.util.Log.w("PlyNova", "Stockfish 19 network unavailable", it) }.isSuccess
            val model = File(directory, "chess_detection.onnx")
            try {
                val expected = context.assets.open("chess_detection.onnx.sha256").bufferedReader().use { it.readText().trim() }
                installPackagedAsset(model,expected) { context.assets.open(model.name) }
            } catch (error: Exception) {
                platformError = "Chess detection model unavailable: ${error.message}"
                android.util.Log.w("PlyNova", "Chess detection model unavailable", error)
            }
            val native = context.applicationInfo.nativeLibraryDir
            val system = envelope(JSONObject().put("command", "system"))
            val features = system.optJSONArray("cpu_features")
            val dotprod=features!=null && (0 until features.length()).any { features.optString(it)=="dotprod" }
            val development = if (dotprod) "libstockfish_dev_dotprod.so" else "libstockfish_dev.so"
            val developmentReady = File(native, development).isFile && runCatching {
                val network = "nn-cffaa7088d7d.nnue"
                installPackagedAsset(File(directory, network), "cffaa7088d7df0b0399bab6b7cc9116f928262890d32f9d28cdfe8a118709ee4") {
                    context.assets.open("networks/$network")
                }
            }.onFailure { android.util.Log.w("PlyNova", "Stockfish development network could not be loaded", it) }.isSuccess
            val stable = if (dotprod && File(native, "libstockfish_dotprod.so").isFile)
                "libstockfish_dotprod.so" else "libstockfish.so"
            val engine = if (developmentReady) development else stable
            val config = File(context.filesDir, "engine_config.txt")
            if (!config.exists()) config.writeText(
                "# ChessPilot Engine Configuration\nsetoption name Hash value 128\nsetoption name Threads value 2\n"
            )
            initialization = JSONObject()
                .put("human_gm_preview", BuildConfig.HUMAN_GM_PREVIEW)
                .put("human_gm_preferred", CoachGuidancePreferences(context).humanGmSelected)
                .put("human_gm_directory", HumanGmFiles.directory(context).absolutePath)
                .put("engine_path", "$native/$engine")
                .put("fallback_engine_path", if (stableReady) "$native/$stable" else null)
                .put("engine_selection_note", if (!developmentReady) "Development executable or verified network unavailable" else null)
                .put("engine_working_directory",directory.absolutePath)
                .put("model_path", model.absolutePath)
                .put("runtime_path", "$native/libonnxruntime.so")
                .put("config_path", config.absolutePath)
            if (!File(native, engine).isFile) {
                platformError = "Android Stockfish is missing from this build"
            }
            session = envelope(JSONObject().put("command", "open").put("storage", File(context.noBackupFilesDir, "plynova.json").absolutePath)).getLong("session")
        }
        return JSONObject()
            .put("session", session)
            .put("state", command("status").getJSONObject("state"))
            .put("resources", initialization)
            .put("platform", JSONObject(status())).toString()
    }
    private fun envelope(request: JSONObject): JSONObject {
        val reply = JSONObject(PlatformBridge.request(request.toString()))
        check(reply.optBoolean("ok")) { reply.optString("error", "Native operation failed") }
        return reply.getJSONObject("result")
    }
    @Synchronized fun command(name: String, values: JSONObject = JSONObject()): JSONObject {
        val id = checkNotNull(session) { "Open PlyNova before starting automation" }
        values.put("command", name).put("session", id)
        return envelope(values)
    }
    @Synchronized fun attachCapture(epoch: Long) {
        check(sessionId() != null && captureEpoch == 0L) { "PlyNova cannot attach this capture" }
        if (BuildConfig.HUMAN_GM_PREVIEW) command("human_gm_stop")
        command("authorize_game")
        captureEpoch = epoch
        platformError = null
    }
    @Synchronized fun dashboard(visible: Boolean) {
        dashboardVisible=visible
        if (visible && !closing && captureEpoch!=0L && session!=null &&
            command("status").getJSONObject("state").optBoolean("busy")) action("stop")
    }
    @Synchronized fun stopCapture(reason: String, expectedEpoch: Long? = null) {
        if (expectedEpoch != null && expectedEpoch != captureEpoch) return
        clearQueuedActions()
        val epoch = captureEpoch
        captureEpoch = 0
        if (epoch != 0L) PlatformBridge.invalidate(epoch, reason)
        platformError = reason
        if (session != null) command("capture_lost", JSONObject().put("reason", reason))
    }
    @Synchronized fun exit(context: Context, done: (String?) -> Unit = {}) {
        if (closing) { done(null); return }
        closing = true
        val id = session
        stopCapture("PlyNova stopped")
        session = null
        context.stopService(android.content.Intent(context, ProjectionService::class.java))
        Thread({
            val error = runCatching {
                if (id != null) envelope(JSONObject().put("command", "close").put("session", id))
                synchronized(this) { initialization = JSONObject() }
            }.exceptionOrNull()
            android.os.Handler(android.os.Looper.getMainLooper()).post {
                synchronized(this) {
                    if (error != null) session = id
                    closing = false
                }
                if (error != null) {
                    platformError = "Could not stop PlyNova: ${error.message}"
                    done(platformError)
                } else {
                    done(null)
                    context.getSystemService(android.app.ActivityManager::class.java).appTasks.forEach { it.finishAndRemoveTask() }
                }
            }
        }, "ChessPilot shutdown").start()
    }
    fun status(): Map<String, Any?> = mapOf(
        "touch" to (PilotTouchService.current != null),
        "capture" to (captureEpoch != 0L),
        "error" to platformError,
        "logging_error" to loggingError,
        "engine_panel_request" to enginePanelRequest,
    )
}
