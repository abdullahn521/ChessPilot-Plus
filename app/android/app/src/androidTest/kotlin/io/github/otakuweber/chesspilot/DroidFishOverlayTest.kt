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
                if (root?.packageName?.toString()?.endsWith("permissioncontroller") == true) {
                    listOf("Don't allow", "Don’t allow", "Deny").firstNotNullOfOrNull { label ->
                        find(root, label)
                    }?.let { tapBounds(automation, it) }
                    false
                } else root?.packageName == "org.petero.droidfish"
            }
            finishDroidFishTour(automation)
            tap(automation,"org.petero.droidfish:id/modeButton")
            tap(automation,"Play White")

            // Establish standard screen sharing only after the target board and mode are ready.
            context.startActivity(Intent(context, RecognitionFixtureActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_REORDER_TO_FRONT))
            await("Capture fixture not foreground") { automation.rootInActiveWindow?.packageName == context.packageName }
            inst.runOnMainSync { activity.requestProjection() }
            tap(automation, "Start")
            await("Screen sharing did not start") { PilotRuntime.captureEpoch != 0L }
            PilotRuntime.command("initialize_capture", resources)
            await("Native board detector not ready") { state().optBoolean("capture_ready") }
            context.startActivity(intent)
            await("DroidFish did not return to the game") { automation.rootInActiveWindow?.packageName == "org.petero.droidfish" }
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
        } finally {
            inst.runOnMainSync {
                activity.endProjection()
                activity.finish()
                PilotTouchService.current?.disableSelf()
            }
        }
    }

    private fun finishDroidFishTour(automation: UiAutomation) {
        val titles = listOf("Left Menu","Right Menu","Chess Board","Buttons","Move List","Analysis information")
        SystemClock.sleep(600)
        repeat(12) {
            val root = automation.rootInActiveWindow ?: return
            val stage = titles.firstOrNull { find(root,it) != null } ?: return
            val area = Rect().apply(root::getBoundsInScreen)
            // The upstream tutorial advances when tapping outside its highlighted control.
            val x = area.centerX()
            val y = area.top + area.height() * (if (stage == "Analysis information") 12 else 80) / 100
            tapBounds(automation,Rect(x-1,y-1,x+1,y+1))
            SystemClock.sleep(450)
        }
        error("DroidFish's first launch tour did not close")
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

    private fun tapBounds(automation: UiAutomation, r: Rect) {
        val now = SystemClock.uptimeMillis()
        for (action in listOf(MotionEvent.ACTION_DOWN,MotionEvent.ACTION_UP)) {
            val event = MotionEvent.obtain(now,SystemClock.uptimeMillis(),action,r.exactCenterX(),r.exactCenterY(),0)
            try { check(automation.injectInputEvent(event,true)) } finally { event.recycle() }
        }
    }
}
