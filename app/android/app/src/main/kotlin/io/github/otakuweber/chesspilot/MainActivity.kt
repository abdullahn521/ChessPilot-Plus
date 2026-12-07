package io.github.otakuweber.chesspilot

import android.app.Activity
import android.content.Intent
import android.media.projection.MediaProjectionConfig
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.Manifest
import android.content.pm.PackageManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import org.json.JSONObject

class MainActivity : FlutterActivity() {
    private var consentPending = false
    private var modelImport: MethodChannel.Result? = null
    private var coachProvider: EvidenceCoachProvider? = null
    private val coachMain = Handler(Looper.getMainLooper())

    private fun tryLocalCoach(request: JSONObject, result: MethodChannel.Result): Boolean {
        fun fallback(reason: String): Boolean {
            request.put("coach_fallback", reason)
            return false
        }
        if (!BuildConfig.HUMAN_GM_LOCAL_COACH ||
            !CoachGuidancePreferences(applicationContext).conversation) return fallback("disabled")
        val provider = coachProvider ?: ConfiguredCoachBackend.create(applicationContext)
            ?.also { coachProvider = it } ?: return fallback("model_unavailable")
        val id = request.getLong("session")
        val position = EvidenceCoachProvider.Position(request.getLong("game"), request.getLong("revision"))
        val raw = PilotRuntime.requestFor(id, "human_gm_coach_prepare", request)
            ?: return fallback("model_unavailable")
        val packet = JSONObject(raw)
        if (packet.optBoolean("use_deterministic")) return fallback("direct_evidence")
        val facts = packet.getJSONArray("facts")
        val history = packet.getJSONArray("history")
        val arguments = JSONObject().put("game", position.game).put("revision", position.revision)
            .put("id", packet.getLong("id"))
        val submitted = SystemClock.elapsedRealtime()
        var delivered = false
        fun complete(outcome: String, answer: EvidenceCoachProvider.Result? = null) {
            if (delivered) return
            delivered = true
            val diagnostic = JSONObject().put("state", outcome)
                .put("elapsed_ms", SystemClock.elapsedRealtime() - submitted)
            if (answer != null) {
                diagnostic.put("queue_ms", answer.queueMs).put("worker_ms", answer.workerMs)
                answer.inference?.let {
                    diagnostic.put("init_ms", it.initMs).put("decode_ms", it.decodeMs)
                }
            }
            val indexes = if (answer?.outcome == EvidenceCoachProvider.Outcome.SELECTED) answer.factJson() else "[]"
            runCatching { PilotRuntime.requestFor(id, "human_gm_coach_complete",
                arguments.put("fact_json", indexes).put("coach_diagnostic", diagnostic)) }
                .fold(result::success, { result.error("coach_stale", it.message, null) })
        }
        provider.bind(position)
        val ticket = provider.ask(position, packet.getString("question"),
            (0 until facts.length()).map { facts.getString(it) },
            (0 until history.length()).map { i ->
                val item = history.getJSONObject(i)
                EvidenceCoachProvider.Turn(item.getString("question"), item.getString("answer"))
            },
        ) { answer ->
            coachMain.post {
                if (provider.isCurrent(answer.ticket)) complete(answer.outcome.wire, answer)
            }
        }
        if (ticket == null) complete("rejected_output")
        else coachMain.postDelayed({ complete("timed_out") }, 1_700)
        return true
    }
    private var gmVoice: HumanGmVoice? = null
    private var voiceKey: String? = null
    private var voiceRequest: MethodChannel.Result? = null
    private var wantsPermission = false
    private fun clearVoice(next: String? = null) {
        if (voiceKey == next) return
        voiceKey = next
        wantsPermission = false
        gmVoice?.setContext(next)
        voiceRequest?.success(null)
        voiceRequest = null
    }
    private fun liveVoiceKey(): String? = if (!BuildConfig.HUMAN_GM_PREVIEW) null else runCatching {
        val state = PilotRuntime.command("human_gm_status")
        if (state.isNull("turn")) null else "${state.getLong("game")}:${state.getLong("revision")}"
    }.getOrNull()
    private fun dictate() {
        val key = voiceKey ?: return
        val voice = gmVoice ?: return
        voice.listen(key, { text ->
            val request = voiceRequest
            voiceRequest = null
            request?.success(text.takeIf { key == liveVoiceKey() })
        }, { message ->
            val request = voiceRequest
            voiceRequest = null
            request?.error("human_gm_voice", message, null)
        })
    }
    override fun onResume() { super.onResume();PilotRuntime.dashboard(true) }
    override fun onPause() { if (!wantsPermission) clearVoice(); PilotRuntime.dashboard(false);super.onPause() }
    override fun onDestroy() {
        clearVoice()
        gmVoice?.close()
        gmVoice = null
        coachProvider?.close()
        coachProvider = null
        super.onDestroy()
    }
    override fun configureFlutterEngine(engine: FlutterEngine) {
        super.configureFlutterEngine(engine)
        MethodChannel(engine.dartExecutor.binaryMessenger, "chesspilot/android").setMethodCallHandler { call, result ->
            try {
                when (call.method) {
                    "connect" -> {
                        val context=applicationContext
                        Thread({
                            val connected=runCatching { PilotRuntime.connect(context) }
                            runOnUiThread {
                                connected.fold({ result.success(it) },{ result.error("android_setup",it.message,null) })
                            }
                        },"ChessPilot setup").start()
                    }
                    "humanGmImport", "humanGmImportGemma" -> {
                        val gemma = call.method == "humanGmImportGemma"
                        check(BuildConfig.HUMAN_GM_PREVIEW && (!gemma || BuildConfig.HUMAN_GM_LOCAL_COACH) && modelImport == null) {
                            "Model import is unavailable or already in progress"
                        }
                        modelImport = result
                        try {
                            @Suppress("DEPRECATION")
                            startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT)
                                .addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"), if (gemma) 905 else 903)
                        } catch (e: Exception) {
                            modelImport = null
                            throw e
                        }
                    }
                    "humanGmPreferences" -> {
                        check(BuildConfig.HUMAN_GM_PREVIEW) { "Live Coach is unavailable" }
                        val args = JSONObject(call.arguments as? String ?: "{}")
                        val prefs = CoachGuidancePreferences(applicationContext)
                        if (args.has("arrows")) prefs.arrows = args.getBoolean("arrows")
                        if (args.has("best_arrow")) prefs.bestArrow = args.getBoolean("best_arrow")
                        if (args.has("warning_arrow")) prefs.warningArrow = args.getBoolean("warning_arrow")
                        if (args.has("conversation")) prefs.conversation = args.getBoolean("conversation")
                        if (args.has("prefer_human_gm")) prefs.humanGmSelected = args.getBoolean("prefer_human_gm")
                        if (args.has("commentary")) prefs.commentary = args.getBoolean("commentary")
                        if (args.has("voice")) prefs.voice = args.getBoolean("voice")
                        result.success(JSONObject().put("local_coach_build", BuildConfig.HUMAN_GM_LOCAL_COACH)
                            .put("arrows", prefs.arrows)
                            .put("best_arrow", prefs.bestArrow).put("warning_arrow", prefs.warningArrow)
                            .put("conversation", prefs.conversation).put("prefer_human_gm", prefs.humanGmSelected)
                            .put("commentary", prefs.commentary).put("voice", prefs.voice).toString())
                    }
                    "humanGmVoice" -> {
                        check(BuildConfig.HUMAN_GM_PREVIEW) { "Human GM voice is unavailable" }
                        val args = JSONObject(call.arguments as String)
                        val action = args.getString("action")
                        if (action == "close") {
                            clearVoice()
                            result.success(null)
                        } else {
                            val key = liveVoiceKey()
                            check(key != null && args.optString("identity") == key) { "Coach position changed" }
                            clearVoice(key)
                            val voice = gmVoice ?: HumanGmVoice(applicationContext).also { gmVoice = it; it.setContext(key) }
                            when (action) {
                                "speak" -> {
                                    voice.setMuted(false)
                                    val outcome = voice.speak(key, args.getString("text"))
                                    check(outcome != HumanGmVoice.SpeechResult.UNAVAILABLE) { "No local speech voice is available" }
                                    result.success(outcome.name)
                                }
                                "mute" -> { voice.setMuted(true); result.success(null) }
                                "interrupt" -> {
                                    voice.interrupt()
                                    voiceRequest?.success(null)
                                    voiceRequest = null
                                    result.success(null)
                                }
                                "listen" -> {
                                    check(voiceRequest == null) { "Microphone is already listening" }
                                    voiceRequest = result
                                    if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
                                        wantsPermission = true
                                        requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), 904)
                                    } else dictate()
                                }
                                else -> error("Unknown voice action")
                            }
                        }
                    }
                    "sessionRequest" -> {
                        val request = org.json.JSONObject(call.arguments as String)
                        val command = request.getString("command")
                        check(command != "human_gm_coach_prepare" && command != "human_gm_coach_complete") {
                            "Coach model transactions are internal"
                        }
                        if (command in setOf("human_gm_start", "human_gm_confirm", "human_gm_stop")) {
                            clearVoice()
                            coachProvider?.bind(null)
                        }
                        if (command != "human_gm_ask" || !tryLocalCoach(request, result)) {
                            result.success(PilotRuntime.requestFor(request.getLong("session"), command, request))
                        }
                    }
                    "status" -> {
                        if (PilotRuntime.dashboardVisible) CloudIntelligence.poll()
                        result.success(PilotRuntime.status())
                    }
                    "shareLogs" -> {
                        val reply=org.json.JSONObject(PlatformBridge.request(org.json.JSONObject().put("command","diagnostics").put("include_tail",true).toString()))
                        check(reply.optBoolean("ok")) {reply.optString("error")}
                        val details=reply.getJSONObject("result")
                        val state = PilotRuntime.sessionId()?.let {
                            PilotRuntime.commandFor(it, "status")?.optJSONObject("state")
                        }
                        val assetHash = runCatching {
                            assets.open("chess_detection.onnx.sha256").bufferedReader().use { it.readText().trim() }
                        }.getOrNull()
                        val executable = state?.optString("engine_executable")?.substringAfterLast('/')
                        val nnue = when {
                            executable.isNullOrBlank() -> null
                            executable.startsWith("libstockfish_dev") -> "nn-cffaa7088d7d.nnue"
                            else -> "nn-1a298aa575a0.nnue"
                        }
                        val build = JSONObject()
                            .put("application_id", BuildConfig.APPLICATION_ID)
                            .put("version", BuildConfig.VERSION_NAME)
                            .put("version_code", BuildConfig.VERSION_CODE)
                            .put("source_commit", BuildConfig.SOURCE_COMMIT)
                            .put("build_type", BuildConfig.BUILD_TYPE)
                            .put("device", Build.MODEL)
                            .put("android_api", Build.VERSION.SDK_INT)
                            .put("packaged_model_sha256", assetHash)
                            .put("engine", state?.optString("engine_name"))
                            .put("engine_variant", state?.optString("engine_variant"))
                            .put("engine_executable", executable)
                            .put("packaged_nnue", nnue)
                            .put("capture_identity", state?.optJSONObject("capture_identity"))
                        val fileLogging = details.optString("file_logging", "memory_only")
                        val loggingError = details.optString("write_error", "").takeUnless { details.isNull("write_error") }
                        val folder=java.io.File(cacheDir,"diagnostics").apply{mkdirs()}
                        val file=java.io.File(folder,"chesspilot-diagnostics.txt")
                        file.writeText("PlyNova diagnostics\n${build.toString(2)}\n${details.getJSONObject("system").toString(2)}\nFile logging: $fileLogging\nFile logging error: ${loggingError ?: "None reported"}\nDropped file records: ${details.optLong("dropped_records")}\n\n${details.optString("tail")}")
                        val uri=androidx.core.content.FileProvider.getUriForFile(this,"$packageName.diagnostics",file)
                        val send=Intent(Intent.ACTION_SEND).setType("text/plain")
                            .putExtra(Intent.EXTRA_STREAM,uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                        send.clipData=android.content.ClipData.newRawUri("PlyNova recent logs",uri)
                        startActivity(Intent.createChooser(send,"Share recent PlyNova logs"))
                        result.success(null)
                    }
                    "shareGame" -> {
                        val id = (call.arguments as? Number)?.toLong()
                            ?: throw IllegalArgumentException("Expected saved game ID")
                        shareGame(id, result)
                    }
                    "enableTouch" -> {
                        startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
                        result.success(null)
                    }
                    "appInfo" -> {
                        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                            Uri.fromParts("package", packageName, null)))
                        result.success(null)
                    }
                    "startCapture" -> {
                        check(PilotTouchService.current != null) { "Enable PlyNova touch control in Accessibility first" }
                        check(!consentPending && PilotRuntime.captureEpoch == 0L) { "Capture is already starting or active" }
                        android.app.AlertDialog.Builder(this)
                            .setTitle("Share a permitted chess game")
                            .setMessage("Use PlyNova with a local opponent, in a controlled test, or in a game that explicitly permits engine assistance.")
                            .setNegativeButton("Cancel", null)
                            .setPositiveButton("This game permits assistance") { _, _ ->
                                consentPending = true
                                if (Build.VERSION.SDK_INT >= 33 &&
                                    checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                                    requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 902)
                                } else requestCaptureConsent()
                            }.show()
                        result.success(null)
                    }
                    "showControls" -> {
                        check(PilotRuntime.captureEpoch != 0L && PilotTouchService.current != null) { "Enable touch control and screen sharing first" }
                        moveTaskToBack(true)
                        result.success(null)
                    }
                    "scanBoard", "calibrateBoard", "confirmRestart" -> {
                        val touch = checkNotNull(PilotTouchService.current) { "Enable PlyNova touch control first" }
                        val command = when (call.method) {
                            "calibrateBoard" -> "calibrate_board"
                            "confirmRestart" -> "confirm_restart"
                            else -> "scan_board"
                        }
                        touch.requestBoardScan(command)
                        moveTaskToBack(true)
                        result.success(null)
                    }
                    "resetOverlayPosition" -> {
                        getSharedPreferences("phone_controls", MODE_PRIVATE).edit()
                            .remove("right").remove("vertical").apply()
                        result.success(null)
                    }
                    "exit" -> PilotRuntime.exit(applicationContext) { error ->
                        if (error == null) result.success(null) else result.error("android_stop", error, null)
                    }
                    "stopCapture" -> {
                        PilotRuntime.stopCapture("Screen sharing stopped")
                        stopService(Intent(this, ProjectionService::class.java))
                        result.success(null)
                    }
                    else -> result.notImplemented()
                }
            } catch (error: Exception) { result.error("android_setup", error.message, null) }
        }
    }
    private fun shareGame(id: Long, result: MethodChannel.Result) {
        val context = applicationContext
        val session = checkNotNull(PilotRuntime.sessionId())
        Thread({
            val prepared = runCatching {
                val pgn = checkNotNull(PilotRuntime.commandFor(session, "game", org.json.JSONObject().put("id", id))).getString("pgn")
                check(pgn.length <= 200_000) { "Saved game is too large to export" }
                val folder = java.io.File(context.cacheDir, "pgn-exports").apply { mkdirs() }
                val cutoff = System.currentTimeMillis() - 86_400_000
                folder.listFiles()?.filter { it.extension == "pgn" && it.lastModified() < cutoff }
                    ?.forEach { it.delete() }
                val file = java.io.File(folder, "PlyNova-$id.pgn")
                file.writeText(pgn)
                val uri = androidx.core.content.FileProvider.getUriForFile(context, "${context.packageName}.diagnostics", file)
                Intent(Intent.ACTION_SEND).setType("application/x-chess-pgn")
                    .putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    .apply { clipData = android.content.ClipData.newRawUri(file.name, uri) }
            }
            runOnUiThread {
                prepared.mapCatching {
                    check(!isFinishing && !isDestroyed) { "Open PlyNova to share a saved game" }
                    startActivity(Intent.createChooser(it, "Share game as PGN"))
                }.fold({ result.success(null) }, { result.error("pgn_export", it.message, null) })
            }
        }, "PlyNova PGN export").start()
    }

    private fun requestCaptureConsent() {
        try {
            val manager = getSystemService(MediaProjectionManager::class.java)
            val intent = if (Build.VERSION.SDK_INT >= 34) manager.createScreenCaptureIntent(MediaProjectionConfig.createConfigForDefaultDisplay())
                else manager.createScreenCaptureIntent()
            @Suppress("DEPRECATION") startActivityForResult(intent, 901)
        } catch (error: Exception) {
            consentPending = false
            PilotRuntime.platformError = "Cannot request screen sharing: ${error.message}"
        }
    }
    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == 902 && consentPending) requestCaptureConsent()
        if (requestCode == 904 && wantsPermission) {
            wantsPermission = false
            if (voiceKey != liveVoiceKey()) clearVoice()
            else if (grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED) dictate()
            else {
                voiceRequest?.error("human_gm_voice", "Microphone permission denied. You can still type.", null)
                voiceRequest = null
            }
        }
    }
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == 903 || requestCode == 905) {
            val result = modelImport ?: return
            modelImport = null
            val uri = data?.data
            if (resultCode != Activity.RESULT_OK || uri == null) {
                result.success(null)
            } else {
                val context = applicationContext
                Thread({
                    val imported = runCatching { HumanGmFiles.import(context, uri, gemma = requestCode == 905) }
                    runOnUiThread {
                        imported.fold({
                            if (requestCode == 905) {
                                coachProvider?.close()
                                coachProvider = null
                            }
                            result.success(it)
                        }, { result.error("model_import", it.message, null) })
                    }
                }, "Human GM model import").start()
            }
            return
        }
        if (requestCode != 901) return
        consentPending = false
        if (resultCode != Activity.RESULT_OK || data == null) {
            PilotRuntime.platformError = "Screen sharing permission was not granted"
            return
        }
        val intent = Intent(this, ProjectionService::class.java).setAction(ProjectionService.START).putExtra("token", data)
        try {
            if (Build.VERSION.SDK_INT >= 26) startForegroundService(intent) else startService(intent)
        } catch (error: Exception) { PilotRuntime.platformError = "Capture service could not start: ${error.message}" }
    }
}
