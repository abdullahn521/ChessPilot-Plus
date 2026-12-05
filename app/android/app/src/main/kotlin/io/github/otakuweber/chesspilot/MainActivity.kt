package io.github.otakuweber.chesspilot

import android.app.Activity
import android.content.Intent
import android.media.projection.MediaProjectionConfig
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.Manifest
import android.content.pm.PackageManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel
import org.json.JSONObject

class MainActivity : FlutterActivity() {
    private var consentPending = false
    override fun onResume() { super.onResume();PilotRuntime.dashboard(true) }
    override fun onPause() { PilotRuntime.dashboard(false);super.onPause() }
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
                    "sessionRequest" -> {
                        val request = org.json.JSONObject(call.arguments as String)
                        result.success(PilotRuntime.requestFor(request.getLong("session"), request.getString("command"), request))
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
                    "scanBoard", "calibrateBoard", "confirmTurn", "confirmRestart" -> {
                        val touch = checkNotNull(PilotTouchService.current) { "Enable PlyNova touch control first" }
                        val command = when (call.method) {
                            "calibrateBoard" -> "calibrate_board"
                            "confirmTurn" -> "confirm_turn"
                            "confirmRestart" -> "confirm_restart"
                            else -> "scan_board"
                        }
                        val values = JSONObject()
                        call.argument<String>("bottom")?.let { values.put("bottom", it) }
                        call.argument<String>("reviewed_placement")?.let { values.put("reviewed_placement", it) }
                        touch.requestBoardScan(command, values)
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
    }
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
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
