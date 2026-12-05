package io.github.otakuweber.chesspilot

import android.accessibilityservice.AccessibilityService
import android.animation.ValueAnimator
import android.content.Intent
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.BitmapFactory
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.InsetDrawable
import android.graphics.drawable.LayerDrawable
import android.graphics.drawable.RippleDrawable
import android.graphics.drawable.StateListDrawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.view.*
import android.widget.Button
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.LinearLayout
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.roundToInt

/** A small native window; the full Flutter dashboard remains the settings surface. */
class PhoneOverlay(private val service: AccessibilityService) {
    private val windows = service.getSystemService(WindowManager::class.java)
    private val preferences = service.getSharedPreferences("phone_controls", 0)
    private var expanded = preferences.getBoolean("expanded", false)
    private var right = preferences.getBoolean("right", true)
    private var vertical = preferences.getFloat("vertical", 0.03f).coerceIn(0f, 1f)
    private var dragging = false
    private var closed = false
    private var layoutPending = true
    private var epoch = 0L
    private val location = IntArray(2)
    private val bounds = Rect()
    private val lastBounds = Rect()
    private var state = JSONObject()
    private var bubble: ImageButton? = null
    private val bubbleLogo by lazy {
        // Decode the 1024 px app logo once at a size appropriate for the small control.
        BitmapDrawable(service.resources,BitmapFactory.decodeResource(service.resources,R.drawable.chesspilot_logo,
            BitmapFactory.Options().apply {inSampleSize=4}))
    }
    private val stopIcon by lazy {service.getDrawable(R.drawable.ic_overlay_stop)}
    private var menu = false
    private var commandError: String? = null
    private var lastControls: Controls? = null
    private var side: Button? = null
    private var reset: ImageButton? = null
    private var details: Button? = null
    private var play: ImageButton? = null
    private var auto: ImageButton? = null
    private var stop: ImageButton? = null
    private val iconTint = ColorStateList(
        arrayOf(intArrayOf(-android.R.attr.state_enabled), intArrayOf()),
        intArrayOf(0xFF9DA7B7.toInt(), Color.WHITE)
    )
    private val statusTint = ColorStateList.valueOf(0xFFFFDA91.toInt())
    private val root = LinearLayout(service).apply {
        orientation = LinearLayout.VERTICAL
        clipToOutline = true
        elevation = 0f
    }
    // Secure overlays block the whole capture on some devices; the bridge masks our measured bounds.
    private val params = WindowManager.LayoutParams(
        dp(if (expanded) OverlayLayout.WIDTH else OverlayLayout.TOUCH), WindowManager.LayoutParams.WRAP_CONTENT,
        WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
            WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
        PixelFormat.TRANSLUCENT
    ).apply { gravity = Gravity.TOP or Gravity.LEFT }
    init {
        render()
        windows.addView(root, params)
        root.viewTreeObserver.addOnPreDrawListener {
            val moved = !dragging && dock()
            if (!moved) publishBounds()
            !moved
        }
    }
    private fun dp(value: Int) = (value * service.resources.displayMetrics.density).roundToInt()
    @Suppress("DEPRECATION")
    private fun usable(): Rect {
        val size = if (Build.VERSION.SDK_INT >= 30) windows.maximumWindowMetrics.bounds else {
            val metrics = android.util.DisplayMetrics()
            windows.defaultDisplay.getRealMetrics(metrics)
            Rect(0, 0, metrics.widthPixels, metrics.heightPixels)
        }
        val insets = root.rootWindowInsets
        if (Build.VERSION.SDK_INT >= 30 && insets != null) {
            val bars = insets.getInsetsIgnoringVisibility(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            return Rect(size.left+bars.left,size.top+bars.top,size.right-bars.right,size.bottom-bars.bottom)
        } else if (insets != null) {
            return Rect(size.left+insets.stableInsetLeft,size.top+insets.stableInsetTop,size.right-insets.stableInsetRight,size.bottom-insets.stableInsetBottom)
        }
        return size
    }
    private fun dock(): Boolean {
        if (closed) return false
        val safe = usable()
        val width = root.width.takeIf { it > 0 } ?: params.width
        val height = root.height.takeIf { it > 0 } ?: dp(OverlayLayout.TOUCH)
        val x = if (right) (safe.right-width).coerceAtLeast(safe.left) else safe.left
        val y = safe.top + ((safe.height()-height).coerceAtLeast(0)*vertical).roundToInt()
        if (params.x != x || params.y != y) {
            params.x=x;params.y=y;layoutPending=true
            windows.updateViewLayout(root, params)
            return true
        }
        return false
    }
    private fun publishBounds() {
        if (closed) return
        val current = PilotRuntime.captureEpoch
        if (current == 0L || root.width <= 0 || root.height <= 0) return
        root.getLocationOnScreen(location)
        val margin = dp(2)
        bounds.set(location[0] - margin, location[1] - margin,
            location[0] + root.width + margin, location[1] + root.height + margin)
        if (current != epoch || bounds != lastBounds) {
            try { PlatformBridge.overlay(current,bounds.left,bounds.top,bounds.right,bounds.bottom,true) }
            catch(error: Exception) {
                layoutPending=true
                if (current==PilotRuntime.captureEpoch) PilotRuntime.stopCapture("Floating controls lost capture mapping: ${error.message}")
                return
            }
            epoch = current
            lastBounds.set(bounds)
        }
        layoutPending=false
    }
    fun inputReady() = !closed && root.isShown && !layoutPending && !dragging && epoch != 0L && epoch == PilotRuntime.captureEpoch
    private fun draggable(view: View, click: () -> Unit) {
        view.setOnClickListener { click() }
        val handler = Handler(Looper.getMainLooper())
        var longPressed = false
        val hold = Runnable {
            if (view.isShown && view.isLongClickable) longPressed = view.performLongClick()
        }
        var downX=0f;var downY=0f;var originX=0;var originY=0
        val slop=ViewConfiguration.get(service).scaledTouchSlop
        view.setOnTouchListener { target,event ->
            when(event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downX=event.rawX;downY=event.rawY;originX=params.x;originY=params.y;dragging=false
                    longPressed = false
                    target.isPressed = true
                    if (target.isLongClickable) handler.postDelayed(hold, ViewConfiguration.getLongPressTimeout().toLong())
                    true
                }
                MotionEvent.ACTION_MOVE -> {
                    if (longPressed) return@setOnTouchListener true
                    val dx=event.rawX-downX;val dy=event.rawY-downY
                    if (!dragging && (abs(dx)>slop || abs(dy)>slop)) {
                        dragging=true
                        handler.removeCallbacks(hold)
                        target.isPressed = false
                        command("stop")
                    }
                    if (dragging) {
                        val safe=usable()
                        params.x=(originX+dx.roundToInt()).coerceIn(safe.left,(safe.right-root.width).coerceAtLeast(safe.left))
                        params.y=(originY+dy.roundToInt()).coerceIn(safe.top,(safe.bottom-root.height).coerceAtLeast(safe.top))
                        layoutPending=true;windows.updateViewLayout(root,params)
                    }
                    true
                }
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    handler.removeCallbacks(hold)
                    target.isPressed = false
                    val moved=dragging;dragging=false
                    if (moved) {
                        val safe=usable()
                        right=params.x+root.width/2>=safe.centerX()
                        vertical=((params.y-safe.top).toFloat()/(safe.height()-root.height).coerceAtLeast(1)).coerceIn(0f,1f)
                        preferences.edit().putBoolean("right",right).putFloat("vertical",vertical).apply()
                        dock()
                    } else if (event.actionMasked == MotionEvent.ACTION_UP && !longPressed) target.performClick()
                    true
                }
                else -> false
            }
        }
    }
    private fun fill(color: Int, radius: Int) = GradientDrawable().apply {
        setColor(color)
        cornerRadius = dp(radius).toFloat()
    }

    private fun glass(radius: Int): LayerDrawable {
        val corner = dp(radius).toFloat()
        val surface = GradientDrawable(GradientDrawable.Orientation.TL_BR,
            intArrayOf(0xF5363D4C.toInt(), 0xF2191D28.toInt())).apply {
            cornerRadius = corner
        }
        val reflection = GradientDrawable(GradientDrawable.Orientation.TL_BR,
            intArrayOf(0x32FFFFFF, 0x08FFFFFF, 0x00FFFFFF)).apply {
            cornerRadius = corner
            setStroke(dp(1), 0x34FFFFFF)
        }
        return LayerDrawable(arrayOf(surface, reflection))
    }

    private fun ripple(normal: Int, active: Int = normal, radius: Int = 11): RippleDrawable {
        val inset = dp(2)
        fun tile(color: Int) = InsetDrawable(fill(color, radius), inset)
        val tiles = StateListDrawable().apply {
            addState(intArrayOf(-android.R.attr.state_enabled), tile(0xFF292D38.toInt()))
            addState(intArrayOf(android.R.attr.state_selected), tile(active))
            addState(intArrayOf(), tile(normal))
        }
        return RippleDrawable(ColorStateList.valueOf(0x36AFC8FF), tiles, tile(Color.WHITE))
    }

    private fun icon(resource: Int, description: String, action: () -> Unit): ImageButton =
        ImageButton(service).apply {
            setImageResource(resource)
            contentDescription = description
            tooltipTextCompat(description)
            scaleType = ImageView.ScaleType.CENTER_INSIDE
            setPadding(dp(13), dp(13), dp(13), dp(13))
            imageTintList = iconTint
            stateListAnimator = null
            background = ripple(TILE)
            setOnClickListener { action() }
        }

    private fun View.tooltipTextCompat(value: String) {
        if (Build.VERSION.SDK_INT >= 26) tooltipText = value
    }

    private fun feedback(view: View?, duration: Long = 175) {
        if (view == null || (Build.VERSION.SDK_INT >= 26 && !ValueAnimator.areAnimatorsEnabled())) return
        view.animate().cancel()
        view.alpha = 0.78f
        view.animate().alpha(1f).setDuration(duration).start()
    }

    private fun command(name: String, values: JSONObject = JSONObject()): Boolean {
        return try {
            val next = PilotRuntime.command(name, values).getJSONObject("state")
            commandError = null
            update(next)
            true
        } catch (error: Exception) {
            commandError = error.message ?: "Command failed"
            update(state)
            false
        }
    }

    private fun toggle() {
        if (closed) return
        expanded = !expanded
        menu = false
        preferences.edit().putBoolean("expanded", expanded).apply()
        layoutPending = true
        render()
        params.width = dp(if (expanded) OverlayLayout.WIDTH else OverlayLayout.TOUCH)
        windows.updateViewLayout(root, params)
        root.post { dock() }
    }

    private fun showMenu(show: Boolean) {
        menu = show
        render()
    }

    private fun openApp() {
        try {
            service.startActivity(Intent(service, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP))
        } catch (error: Exception) {
            commandError = "Cannot open dashboard: ${error.message}"
            update(state)
        }
    }

    private fun render() {
        root.removeAllViews()
        bubble = null
        side = null
        reset = null
        details = null
        play = null
        auto = null
        stop = null
        lastControls = null
        root.background = glass(if (expanded) 15 else 24)
        if (!expanded) renderBubble() else renderPanel()
        update(state)
        feedback(root.getChildAt(0))
    }

    private fun renderBubble() {
        root.setPadding(0, 0, 0, 0)
        val control = icon(R.drawable.ic_overlay_stop, "Expand ChessPilot+ controls") {}.apply {
            setPadding(dp(6), dp(6), dp(6), dp(6))
            scaleType = ImageView.ScaleType.FIT_CENTER
            background = ripple(TILE, ACTIVE, 24)
        }
        bubble = control
        draggable(control) { if (state.optBoolean("busy")) command("stop") else toggle() }
        root.addView(control, LinearLayout.LayoutParams(-1, dp(OverlayLayout.TOUCH)))
    }

    private fun panelRow(vararg controls: View): LinearLayout = LinearLayout(service).apply {
        isBaselineAligned = false
        for (control in controls) {
            addView(control, LinearLayout.LayoutParams(0, dp(OverlayLayout.TOUCH), 1f))
        }
    }

    private fun renderPanel() {
        root.setPadding(dp(OverlayLayout.SIDE_PADDING), dp(OverlayLayout.VERTICAL_PADDING), dp(OverlayLayout.SIDE_PADDING), dp(OverlayLayout.VERTICAL_PADDING))
        val top: LinearLayout
        val bottom: LinearLayout
        stop = icon(R.drawable.ic_overlay_stop, "Stop operation") { command("stop") }.apply {
            background = ripple(0xFF48343D.toInt())
        }
        if (menu) {
            val back = icon(R.drawable.ic_overlay_back, "Back to controls") { showMenu(false) }
            val minimise = icon(R.drawable.ic_overlay_minimise, "Minimise") { toggle() }
            val exit = icon(R.drawable.ic_overlay_exit, "Stop sharing and exit ChessPilot+") {
                PilotRuntime.exit(service)
            }
            top = panelRow(back, minimise, exit)
            val status = label().apply {
                maxLines = 2
                ellipsize = TextUtils.TruncateAt.END
                textSize = 11f
                setTextColor(Color.WHITE)
                background = ripple(TILE)
            }
            details = status
            draggable(status) { openApp() }
            bottom = panelRow(status, checkNotNull(stop))
            (status.layoutParams as LinearLayout.LayoutParams).weight = 2f
        } else {
            side = label().apply {
                isSingleLine = true
                compoundDrawablePadding = dp(2)
                setOnClickListener { switchSide() }
            }
            reset = icon(R.drawable.ic_overlay_reset, "New game") {
                if (command("new_game")) feedback(reset)
            }
            val more = icon(R.drawable.ic_overlay_more, "Controls menu: minimise, game status and exit. Hold to minimise") {}
            draggable(more) { showMenu(true) }
            more.setOnLongClickListener { toggle(); true }
            top = panelRow(checkNotNull(side), checkNotNull(reset), more)
            play = icon(R.drawable.ic_overlay_play, "Play next move") {
                if (inputReady()) command("play")
            }
            auto = icon(R.drawable.ic_overlay_auto, "Enable automatic moves") {
                val enabled = !state.optBoolean("auto_mode")
                if (!enabled || inputReady()) {
                    if (command("set_auto", JSONObject().put("enabled", enabled))) feedback(auto)
                }
            }.apply { background = ripple(TILE, ACTIVE) }
            bottom = panelRow(checkNotNull(play), checkNotNull(auto), checkNotNull(stop))
        }
        root.addView(top)
        root.addView(bottom, LinearLayout.LayoutParams(-1, dp(OverlayLayout.TOUCH)).apply {
            topMargin = dp(OverlayLayout.ROW_GAP)
        })
    }

    private fun label() = Button(service).apply {
        isAllCaps = false
        includeFontPadding = false
        minWidth = 0
        minHeight = 0
        minimumWidth = 0
        minimumHeight = 0
        gravity = Gravity.CENTER
        stateListAnimator = null
        setPadding(dp(4), 0, dp(4), 0)
        setTypeface(null, Typeface.BOLD)
    }

    private fun switchSide() {
        val next = if (state.optString("color") == "w") "b" else "w"
        if (command("new_game", JSONObject().put("color", next))) feedback(side)
    }

    private data class Controls(
        val color: String,
        val busy: Boolean,
        val automatic: Boolean,
        val canPlay: Boolean,
        val canAuto: Boolean,
        val sharingReady: Boolean,
        val status: String,
        val result: String,
        val error: String?,
        val depth: Int,
    )

    fun update(snapshot: JSONObject) {
        if (closed) return
        state = snapshot
        val color = snapshot.optString("color")
        val busy = snapshot.optBoolean("busy")
        val automatic = snapshot.optBoolean("auto_mode")
        val result = snapshot.optString("game_result", "").takeUnless { it == "null" }.orEmpty()
        val sharingReady = snapshot.optBoolean("automation_ready")
        val canPlay = !busy && result.isEmpty() && (color == "w" || color == "b") &&
            snapshot.optBoolean("engine_ready") && sharingReady && !automatic
        val current = Controls(color, busy, automatic, canPlay,
            automatic || canPlay && snapshot.optBoolean("auto_available"), sharingReady,
            snapshot.optString("status"), result,
            commandError ?: if (snapshot.isNull("error")) null else snapshot.optString("error"),
            snapshot.optInt("depth", 10))
        val previous = lastControls
        if (current == previous) return
        if (current.color != previous?.color) updateSide(current.color)
        lastControls = current

        bubble?.apply {
            setImageDrawable(if (busy) stopIcon else bubbleLogo)
            contentDescription = if (busy) "Stop operation" else "Expand ChessPilot+ controls"
            isSelected = busy
        }
        side?.isEnabled = !busy
        reset?.apply {
            isEnabled = !busy
            val problem = current.error != null
            if (previous == null || current.error != previous.error || current.result != previous.result) {
                setImageResource(when {
                    problem -> R.drawable.ic_overlay_issue
                    result.isNotEmpty() -> R.drawable.ic_overlay_finish
                    else -> R.drawable.ic_overlay_reset
                })
                contentDescription = if (problem || result.isNotEmpty()) "${statusText(current)}. New game" else "New game"
                tooltipTextCompat(contentDescription.toString())
                imageTintList = if (problem || result.isNotEmpty()) statusTint else iconTint
            }
        }
        details?.apply {
            text = statusText(current)
            contentDescription = current.error ?: "${statusText(current)}. Search depth ${current.depth}. Open dashboard"
        }
        play?.isEnabled = current.canPlay
        auto?.apply {
            isEnabled = current.canAuto
            isSelected = automatic
            contentDescription = if (automatic) "Disable automatic moves" else "Enable automatic moves"
            tooltipTextCompat(contentDescription.toString())
        }
        stop?.isEnabled = busy || automatic
    }

    private fun updateSide(color: String) {
        side?.apply {
            val white = color == "w"
            val selected = white || color == "b"
            val ink = if (white) 0xFF181C25.toInt() else 0xFFF8FAFF.toInt()
            val surface = if (white) 0xFFF1F3FB.toInt() else 0xFF11141D.toInt()
            val border = if (white) 0xFFBBC5D7.toInt() else 0xFF65758E.toInt()
            val tile = fill(surface, 11).apply { setStroke(dp(1), border) }
            background = RippleDrawable(ColorStateList.valueOf(if (white) 0x300A1A34 else 0x36FFFFFF),
                InsetDrawable(tile, dp(2)), null)
            val piece = service.getDrawable(R.drawable.ic_overlay_pawn)?.mutate()?.apply {
                setTint(ink)
                setBounds(0, 0, dp(16), dp(16))
            }
            setCompoundDrawablesRelative(piece, null, null, null)
            setTextColor(ink)
            textSize = 13f
            text = when (color) { "w" -> "W"; "b" -> "B"; else -> "?" }
            contentDescription = when (color) {
                "w" -> "White selected. Switch to Black"
                "b" -> "Black selected. Switch to White"
                else -> "No side selected. Select White"
            }
            tooltipTextCompat(contentDescription.toString())
            isSelected = selected
        }
    }

    private fun statusText(controls: Controls) = when {
        controls.error != null -> "Open details"
        controls.result == "checkmate" -> "Checkmate"
        controls.result == "stalemate" -> "Stalemate"
        controls.result.isNotEmpty() -> "Game over"
        controls.status == "Stopping..." -> "Stopping…"
        controls.status.startsWith("Waiting") -> "Waiting"
        controls.automatic -> "Auto on"
        controls.busy -> "Working"
        controls.color != "w" && controls.color != "b" -> "Choose a side"
        !controls.sharingReady -> "Check sharing"
        else -> controls.status.ifBlank { "Ready" }
    }

    fun close() {
        if (closed) return
        closed = true
        windows.removeViewImmediate(root)
        if (epoch != 0L && epoch == PilotRuntime.captureEpoch) PlatformBridge.overlay(epoch, 0, 0, 0, 0, false)
        epoch = 0
    }

    private companion object {
        val TILE = 0xFF384252.toInt()
        val ACTIVE = 0xFF355986.toInt()
    }
}
