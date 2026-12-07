package io.github.otakuweber.chesspilot

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.graphics.Path
import android.app.KeyguardManager
import android.content.pm.PackageManager
import android.os.Build
import android.os.PowerManager
import android.view.Display
import java.security.MessageDigest
import android.os.Handler
import android.os.Looper
import android.view.accessibility.AccessibilityEvent
import org.json.JSONObject

class PilotTouchService : AccessibilityService() {
    companion object {
        @Volatile var current: PilotTouchService? = null; private set
        private const val OFFLINE_PACKAGE = "org.petero.droidfish"
        private const val OFFLINE_ACTIVITY = "org.petero.droidfish.DroidFish"
        private const val OFFLINE_VERSION = 100L
        // F-Droid signer index for org.petero.droidfish; version 100 is DroidFish 1.90.
        private const val OFFLINE_SIGNER = "667627ffe56b46d76ecc5fa2264ca5747373c7fb93d5d4f199302f521b4aeabc"
    }
    private val handler = Handler(Looper.getMainLooper())
    private var approvedEpoch = 0L // Main looper only; authorization never migrates across captures.
    private var active = false
    private var overlay: PhoneOverlay? = null
    private var lastSnapshot = 0L
    private var lastScan = 0L
    private val delayedScanToken = java.util.concurrent.atomic.AtomicLong()
    @Volatile private var manualScanPending = false
    private val poll = object : Runnable {
        override fun run() {
            if (current !== this@PilotTouchService) return
            try {
                val epoch = PilotRuntime.captureEpoch
                revokeIfUnusable(epoch)
                if (epoch != 0L && !PilotRuntime.dashboardVisible) {
                    if (overlay == null) overlay = PhoneOverlay(this@PilotTouchService)
                    val now=android.os.SystemClock.uptimeMillis()
                    if (now-lastSnapshot>=250) {
                        val state = PilotRuntime.command("status").getJSONObject("state")
                        overlay?.update(state)
                        if (state.optJSONObject("tablebase")?.optBoolean("enabled") == true ||
                            state.optJSONObject("intelligence")?.optBoolean("enabled") == true) CloudIntelligence.poll()
                        val userActionPending = PilotRuntime.drainPending()
                        if (!userActionPending && !manualScanPending &&
                            overlay?.inputReady() == true && state.optBoolean("auto_scan_available") &&
                            now - lastScan >= 3_000) {
                            runCatching { PilotRuntime.command("auto_scan") }
                                .onFailure { android.util.Log.d("PlyNova", "Automatic scan deferred: ${it.message}") }
                            lastScan = now
                        }
                        lastSnapshot=now
                    }
                } else {
                    overlay?.close();overlay=null
                }
                if (!active && epoch != 0L && overlay?.inputReady() == true) {
                    PlatformBridge.takeGesture(epoch)?.let { dispatch(JSONObject(it)) }
                }
            } catch (error: Exception) {
                PilotRuntime.stopCapture("Touch service failed: ${error.message}")
            }
            if (PilotRuntime.captureEpoch != 0L) handler.postDelayed(this, 16)
        }
    }
    override fun onServiceConnected() {
        current = this
        android.util.Log.i("ChessPilotTouch", "Connected ${System.identityHashCode(this)}")
        PlatformBridge.inputConnected(true)
        captureStarted()
    }
    fun captureStarted() {
        handler.removeCallbacks(poll)
        handler.post(poll)
    }
    fun cancelDelayedScan() {
        delayedScanToken.incrementAndGet()
        manualScanPending = false
    }

    fun requestBoardScan(command: String, values: JSONObject = JSONObject()) {
        check(!manualScanPending) { "A board scan is already pending" }
        val epoch = PilotRuntime.captureEpoch
        check(epoch != 0L) { "Start sharing a permitted board first" }
        val session = checkNotNull(PilotRuntime.sessionId())
        val state = PilotRuntime.command("status").getJSONObject("state")
        val identity = checkNotNull(PilotRuntime.BoardIdentity.from(state))
        val restoreOverlay = PilotRuntime.dashboardVisible
        val token = delayedScanToken.incrementAndGet()
        manualScanPending = true
        val deadline = android.os.SystemClock.uptimeMillis() + 3_000
        val dispatchWhenReady = object : Runnable {
            override fun run() {
                if (token != delayedScanToken.get()) {
                    android.util.Log.i("PlyNova", "$command superseded before dispatch")
                    return
                }
                val sameSession = current === this@PilotTouchService &&
                    session == PilotRuntime.sessionId() && epoch == PilotRuntime.captureEpoch
                val returnReady = !PilotRuntime.dashboardVisible && overlay?.inputReady() == true
                if (sameSession && !returnReady && android.os.SystemClock.uptimeMillis() < deadline) {
                    handler.postDelayed(this, 75)
                    return
                }
                manualScanPending = false
                if (!sameSession || !returnReady) {
                    android.util.Log.i("PlyNova", "$command superseded: session, capture, or overlay unavailable")
                    if (sameSession) android.widget.Toast.makeText(this@PilotTouchService,
                        "Board sharing did not settle. Return to the board and try again.",
                        android.widget.Toast.LENGTH_SHORT).show()
                    return
                }
                runCatching {
                    val latest = PilotRuntime.commandFor(session, "status")?.getJSONObject("state")
                    val active = latest?.let { PilotRuntime.BoardIdentity.from(it) }
                    // Hiding/recreating our own overlay changes its revision, not the approved position.
                    val expected = if (restoreOverlay && active != null) identity.copy(revision = active.revision) else identity
                    check(active == expected) { "Board changed. Try the scan again." }
                    lastScan = android.os.SystemClock.uptimeMillis()
                    PilotRuntime.action(command, values)
                }.onFailure {
                    android.util.Log.i("PlyNova", "$command rejected: ${it.message}")
                    android.widget.Toast.makeText(this@PilotTouchService, it.message,
                        android.widget.Toast.LENGTH_SHORT).show()
                }
            }
        }
        handler.postDelayed(dispatchWhenReady, 550)
    }

    private fun dispatch(action: JSONObject) {
        val epoch = action.getLong("epoch")
        val id = action.getLong("id")
        if (epoch != PilotRuntime.captureEpoch || active) {
            PlatformBridge.gestureResult(epoch, id, 1)
            return
        }
        try {
            revokeIfUnusable(epoch)
            if (!ProjectionService.geometryIsCurrent() || magnificationController.scale != 1f) {
                PlatformBridge.gestureResult(epoch, id, 1)
                PilotRuntime.stopCapture("Display geometry or magnification changed; restart capture")
                return
            }
            val x1 = action.getDouble("x1").toFloat()
            val y1 = action.getDouble("y1").toFloat()
            val x2 = action.getDouble("x2").toFloat()
            val y2 = action.getDouble("y2").toFloat()
            val path = Path().apply {
                moveTo(x1, y1)
                if (x1 != x2 || y1 != y2) lineTo(x2, y2)
            }
            val gesture = GestureDescription.Builder().addStroke(
                GestureDescription.StrokeDescription(path, 0, action.getLong("duration"))
            ).build()
            if (overlay?.inputReady() != true || !PlatformBridge.gestureCurrent(epoch, id)) {
                PlatformBridge.gestureResult(epoch, id, 1)
                return
            }
            overlay?.invalidateCoachGuidance()
            active = true
            val submittedAt = android.os.SystemClock.elapsedRealtimeNanos()
            val accepted = dispatchGesture(gesture, object : GestureResultCallback() {
                override fun onCompleted(description: GestureDescription) { finish(0) }
                override fun onCancelled(description: GestureDescription) { finish(2) }
                private fun finish(result: Int) {
                    active = false
                    PlatformBridge.gestureResult(epoch, id, result)
                }
            }, handler)
            if (BuildConfig.DEBUG) android.util.Log.i("NovaPlyTiming",
                "gesture epoch=$epoch id=$id elapsed_ns=$submittedAt accepted=$accepted")
            if (!accepted) {
                active = false
                PlatformBridge.gestureResult(epoch, id, 1)
            }
        } catch (error: Exception) {
            active = false
            PlatformBridge.gestureResult(epoch, id, 2)
            PilotRuntime.stopCapture("Touch dispatch failed: ${error.message}")
        }
    }
    private fun revokeBoard() {
        val epoch = approvedEpoch
        approvedEpoch = 0L
        if (epoch != 0L) {
            PlatformBridge.approvedBoard(epoch, false)
            overlay?.invalidateCoachGuidance()
        }
    }

    private fun eligibleCapture(epoch: Long): Boolean =
        epoch != 0L && current === this && epoch == PilotRuntime.captureEpoch &&
            !PilotRuntime.dashboardVisible &&
            getSystemService(PowerManager::class.java)?.isInteractive == true &&
            getSystemService(KeyguardManager::class.java)?.isKeyguardLocked == false &&
            ProjectionService.geometryIsCurrent()

    private fun revokeIfUnusable(epoch: Long) {
        if (approvedEpoch != 0L && (approvedEpoch != epoch || !eligibleCapture(epoch))) revokeBoard()
    }

    @Suppress("DEPRECATION")
    private fun expectedOfflineSigner(): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P) return false
        return runCatching {
            val info = packageManager.getPackageInfo(OFFLINE_PACKAGE, PackageManager.GET_SIGNING_CERTIFICATES)
            val signer = info.signingInfo?.apkContentsSigners?.singleOrNull() ?: return false
            val digest = MessageDigest.getInstance("SHA-256").digest(signer.toByteArray())
            info.longVersionCode == OFFLINE_VERSION &&
                digest.joinToString("") { "%02x".format(it.toInt() and 0xff) } == OFFLINE_SIGNER
        }.getOrDefault(false)
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        if (event == null || event.eventType == AccessibilityEvent.TYPE_WINDOWS_CHANGED) {
            revokeBoard()
            return
        }
        if (event.eventType != AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED) return
        val epoch = PilotRuntime.captureEpoch
        val onDefaultDisplay = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            event.displayId == Display.DEFAULT_DISPLAY
        if (!onDefaultDisplay || !event.isFullScreen ||
            event.packageName?.toString() != OFFLINE_PACKAGE ||
            event.className?.toString() != OFFLINE_ACTIVITY ||
            !eligibleCapture(epoch) || !expectedOfflineSigner() || !eligibleCapture(epoch)) {
            revokeBoard()
            return
        }
        if (approvedEpoch != epoch) {
            revokeBoard()
            approvedEpoch = epoch
            PlatformBridge.approvedBoard(epoch, true)
        }
    }
    override fun onConfigurationChanged(configuration: android.content.res.Configuration) {
        super.onConfigurationChanged(configuration)
        revokeBoard()
        if(PilotRuntime.captureEpoch!=0L) PilotRuntime.action("stop")
        overlay?.close();overlay=null
    }
    override fun onInterrupt() {
        revokeBoard()
        PilotRuntime.stopCapture("Accessibility service interrupted")
    }
    override fun onDestroy() {
        handler.removeCallbacks(poll)
        revokeBoard()
        cancelDelayedScan()
        overlay?.close();overlay=null
        android.util.Log.i("ChessPilotTouch", "Destroyed ${System.identityHashCode(this)}; owner=${current === this}")
        if (current === this) {
            current = null
            PlatformBridge.inputConnected(false)
            PilotRuntime.stopCapture("Touch control is off. Enable PlyNova in Android Accessibility, then share your display again.")
        }
        super.onDestroy()
    }
}
