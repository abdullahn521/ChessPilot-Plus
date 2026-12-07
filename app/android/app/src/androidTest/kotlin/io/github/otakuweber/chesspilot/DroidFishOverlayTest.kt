package io.github.otakuweber.chesspilot

import android.app.UiAutomation
import android.content.Intent
import android.graphics.Rect
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONObject
import org.junit.Test

class DroidFishOverlayTest {
    @Test fun verifiedOfflineBotUsesFreshFramesWithoutReview() {
        val inst = InstrumentationRegistry.getInstrumentation()
        val context = inst.targetContext
        val automation = inst.getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        automation.serviceInfo = automation.serviceInfo.apply { flags = flags or android.accessibilityservice.AccessibilityServiceInfo.FLAG_REPORT_VIEW_IDS }
        // Keep NovaPly's floating window outside DroidFish's board and upper action row.
        context.getSharedPreferences("phone_controls",0).edit()
            .putBoolean("expanded",false).putFloat("vertical",0.96f).commit()
        val activity = inst.startActivitySync(
            Intent(context, RecognitionFixtureActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        ) as RecognitionFixtureActivity
        try {
            val component = context.packageName + "/io.github.otakuweber.chesspilot.PilotTouchService"
            shell(automation,"settings put secure enabled_accessibility_services $component")
            shell(automation,"settings put secure accessibility_enabled 1")
            await("Accessibility service not enabled") { PilotTouchService.current != null }
            val resources = JSONObject(PilotRuntime.connect(context)).getJSONObject("resources")
            PilotRuntime.command("initialize_engine", resources)
            await("Stockfish not ready") { state().optBoolean("engine_ready") }
            PilotRuntime.command("configure", JSONObject()
                .put("mode","click").put("profile","bullet_extreme")
                .put("auto_recognition",false))
            val intent = checkNotNull(context.packageManager.getLaunchIntentForPackage("org.petero.droidfish"))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_REORDER_TO_FRONT)
            context.startActivity(intent)
            await("DroidFish not foreground") {
                val root = automation.rootInActiveWindow
                if (root?.packageName == "android" &&
                    listOf("Pixel Launcher isn't responding", "Pixel Launcher isn’t responding")
                        .any { find(root, it) != null }) {
                    // Hosted Pixel launcher can ANR during boot; dismiss this unrelated
                    // process only. Never dismiss a failure of the app under test.
                    find(root, "Close app")?.let { tapBounds(automation, it) }
                    false
                } else if (root?.packageName?.toString()?.endsWith("permissioncontroller") == true) {
                    listOf("Don't allow", "Don’t allow", "Deny").firstNotNullOfOrNull { label ->
                        find(root, label)
                    }?.let { tapBounds(automation, it) }
                    false
                } else root?.packageName == "org.petero.droidfish"
            }
            finishDroidFishTour(automation)
            choosePlayWhite(automation)

            // Establish standard screen sharing only after the target board and mode are ready.
            context.startActivity(Intent(context, RecognitionFixtureActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_REORDER_TO_FRONT))
            await("Capture fixture not foreground") { automation.rootInActiveWindow?.packageName == context.packageName }
            inst.runOnMainSync { activity.requestProjection() }
            MediaProjectionConsent.grant(automation, activity)
            await("Screen sharing did not start") { PilotRuntime.captureEpoch != 0L }
            PilotRuntime.command("initialize_capture", resources)
            await("Native board detector not ready") { state().optBoolean("capture_ready") }
            context.startActivity(intent)
            await("DroidFish did not return to the game") { automation.rootInActiveWindow?.packageName == "org.petero.droidfish" }
            // Foreground accessibility can arrive before the first frame from
            // that new surface. Let the existing scan establish the initial board
            // before the timed Auto opponent-response portion of the test.
            for (attempt in 1..3) {
                PilotRuntime.action("scan_board")
                await("Initial board scan did not finish") { !state().optBoolean("busy") }
                if (state().optBoolean("turn_confirmed")) break
                SystemClock.sleep(700)
            }
            check(state().optBoolean("turn_confirmed")) { "DroidFish initial capture not confirmed: " + state() }
            // Keep the uncut recording even if the first or second move fails.
            shell(automation, "touch /data/local/tmp/nova-start-recording")
            await("Recorder did not open its output") {
                ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand(
                    "ls /data/local/tmp/plynova-evidence/gameplay.mp4"
                )).bufferedReader().use {
                    it.readText().trim() == "/data/local/tmp/plynova-evidence/gameplay.mp4"
                }
            }
            PilotRuntime.action("reload_auto")
            await("Scoped overlay did not enter fast mode: " + state()) {
                PlatformBridge.fastFrames(PilotRuntime.captureEpoch)
            }
            await("No real move, bot reply and next overlay move: " + state()) {
                (state().optJSONArray("recent_moves")?.length() ?: 0) >= 3
            }
            val recent = state().getJSONArray("recent_moves")
            check(recent.length() >= 3)
            val shot = checkNotNull(automation.takeScreenshot())
            val pipes = automation.executeShellCommandRw("dd of=/data/local/tmp/plynova-evidence/droidfish-fresh.png")
            ParcelFileDescriptor.AutoCloseOutputStream(pipes[1]).use {
                check(shot.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it))
            }
            ParcelFileDescriptor.AutoCloseInputStream(pipes[0]).use { it.readBytes() }
            shot.recycle()
            PilotRuntime.action("stop")
            await("Fast capture continued after Stop") { !PlatformBridge.fastFrames(PilotRuntime.captureEpoch) }
        } catch (failure: Throwable) {
            runCatching {
                val info = PilotRuntime.command("diagnostics", JSONObject().put("include_tail",true))
                val pipes = automation.executeShellCommandRw("dd of=/data/local/tmp/plynova-evidence/native-diagnostics.json")
                ParcelFileDescriptor.AutoCloseOutputStream(pipes[1]).use { stream ->
                    stream.write(info.toString().toByteArray())
                }
                ParcelFileDescriptor.AutoCloseInputStream(pipes[0]).use { it.readBytes() }
            }
            throw failure
        } finally {
            try {
                // connectedDebugAndroidTest uninstalls the target afterwards.
                val log = java.io.File(context.filesDir, "logs/chesspilot-native.log")
                val pipes = automation.executeShellCommandRw("dd of=/data/local/tmp/plynova-evidence/session.log")
                ParcelFileDescriptor.AutoCloseOutputStream(pipes[1]).use { output ->
                    log.inputStream().use { input -> input.copyTo(output) }
                }
                ParcelFileDescriptor.AutoCloseInputStream(pipes[0]).use { it.readBytes() }
            } finally {
                inst.runOnMainSync {
                    activity.endProjection()
                    activity.finish()
                    PilotTouchService.current?.disableSelf()
                }
            }
        }
    }

    private fun finishDroidFishTour(automation: UiAutomation) {
        val titles = listOf("Left Menu","Right Menu","Chess Board","Buttons","Move List","Analysis information")
        // DroidFish closes its first-run tour on configuration changes. Exercise that
        // normal UI path on the isolated emulator, before MediaProjection captures.
        val initial = automation.rootInActiveWindow?.let { node ->
            Rect().apply(node::getBoundsInScreen)
        }
        if (initial != null && initial.height() > initial.width()) {
            check(automation.setRotation(UiAutomation.ROTATION_FREEZE_90))
            await("DroidFish did not relayout horizontally") {
                val node = automation.rootInActiveWindow
                node != null && node.packageName == "org.petero.droidfish" &&
                    Rect().apply(node::getBoundsInScreen).let { it.width() > it.height() }
            }
        }
        check(automation.setRotation(UiAutomation.ROTATION_FREEZE_0))
        await("DroidFish did not return to portrait without its tour") {
            val root = automation.rootInActiveWindow
            root != null && root.packageName == "org.petero.droidfish" &&
                Rect().apply(root::getBoundsInScreen).let { it.height() > it.width() } &&
                titles.none { title -> find(root, title) != null }
        }
    }

    private fun shell(automation: UiAutomation, command: String) {
        ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand(command)).use { it.readBytes() }
    }

    private fun state() = PilotRuntime.command("status").getJSONObject("state")

    private fun await(message: String, ready: () -> Boolean) {
        val deadline = SystemClock.uptimeMillis() + 35_000
        while (SystemClock.uptimeMillis() < deadline) {
            if (ready()) return
            SystemClock.sleep(75)
        }
        error(message + " (latest: " + runCatching { state() }.getOrNull() + ")")
    }

    private fun find(node: AccessibilityNodeInfo?, label: String): Rect? {
        if (node == null) return null
        if (node.isVisibleToUser && (node.viewIdResourceName == label || listOfNotNull(node.text,node.contentDescription)
                .any { it.lineSequence().any { row -> row.trim().equals(label,true) } })) {
            return Rect().apply(node::getBoundsInScreen).takeUnless { it.isEmpty }
        }
        for (index in 0 until node.childCount) {
            find(node.getChild(index), label)?.let { return it }
        }
        return null
    }

    private fun tap(automation: UiAutomation,label: String) {
        var target: Rect? = null
        await("Missing $label") {
            target = find(automation.rootInActiveWindow,label)
            target != null
        }
        tapBounds(automation, checkNotNull(target))
    }

    private fun choosePlayWhite(automation: UiAutomation) {
        val targetPackage = "org.petero.droidfish"
        val modeButton = "$targetPackage:id/modeButton"
        repeat(3) { attempt ->
            val before = automation.rootInActiveWindow
            check(before?.packageName?.toString() == targetPackage) { "DroidFish mode chooser lost focus" }
            find(before, "Play White")?.let { tapBounds(automation, it); return }
            val opener = checkNotNull(find(before, modeButton)) { "Missing signed fixture mode button" }
            tapBounds(automation, opener)
            val deadline = SystemClock.uptimeMillis() + 2_500
            while (SystemClock.uptimeMillis() < deadline) {
                val root = automation.rootInActiveWindow
                if (root?.packageName?.toString() == targetPackage) {
                    find(root, "Play White")?.let { tapBounds(automation, it); return }
                }
                SystemClock.sleep(75)
            }
            android.util.Log.w("NovaPlyTiming", "Play White menu not observed after fixture tap ${attempt + 1}")
        }
        error("Missing Play White after three fixture menu-opening attempts")
    }

    private fun tapBounds(automation: UiAutomation, r: Rect) {
        val now = SystemClock.uptimeMillis()
        for (action in listOf(MotionEvent.ACTION_DOWN,MotionEvent.ACTION_UP)) {
            val event = MotionEvent.obtain(now,SystemClock.uptimeMillis(),action,r.exactCenterX(),r.exactCenterY(),0)
            try { check(automation.injectInputEvent(event,true)) } finally { event.recycle() }
        }
    }
}
