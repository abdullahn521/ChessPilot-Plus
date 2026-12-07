package io.github.otakuweber.chesspilot

import android.content.Context
import android.os.IBinder
import android.animation.Animator
import android.animation.AnimatorListenerAdapter
import android.animation.ValueAnimator
import android.animation.ObjectAnimator
import android.view.animation.OvershootInterpolator
import android.view.animation.DecelerateInterpolator
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.InsetDrawable
import android.graphics.drawable.LayerDrawable
import android.graphics.drawable.RippleDrawable
import android.graphics.drawable.StateListDrawable
import android.graphics.drawable.TransitionDrawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.view.*
import android.widget.Button
import android.widget.ImageButton
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.Toast
import android.widget.TextView
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.roundToInt

/** A small native window; the full Flutter dashboard remains the settings surface. */
internal class PhoneOverlay(
    private val service: Context,
    private val windows: WindowManager = service.getSystemService(WindowManager::class.java),
    private val windowType: Int = WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
    private val windowToken: IBinder? = null,
) {
    private val preferences = service.getSharedPreferences("phone_controls", 0)
    private var expanded = preferences.getBoolean("expanded", true)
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
    private val bubbleLogo by lazy { service.getDrawable(R.drawable.plynova_mark) }
    private val stopIcon by lazy {service.getDrawable(R.drawable.pn_stop)}
    private var panel: LinearLayout? = null
    private var intelligence: OverlayIntelligence? = null
    private var coachEnabled = false
    private var strip: TextView? = null
    private var inlinePanel = false
    private var panelParams: WindowManager.LayoutParams? = null
    private var panelMeasured = false
    private var lastPanel: Rect? = null
    private var expand: ImageButton? = null
    private var lastControls: Controls? = null
    private var side: Button? = null
    private var sideFlip: ValueAnimator? = null
    private var reset: ImageButton? = null
    private var play: ImageButton? = null
    private var auto: ImageButton? = null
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
        if (expanded) OverlayLayout.widthPx(dp(OverlayLayout.TOUCH)) else dp(OverlayLayout.TOUCH), WindowManager.LayoutParams.WRAP_CONTENT,
        windowType,
        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
            WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
        PixelFormat.TRANSLUCENT
    ).apply { gravity = Gravity.TOP or Gravity.LEFT; token = windowToken }
    init {
        render()
        windows.addView(root, params)
        root.viewTreeObserver.addOnPreDrawListener {
            val moved = !dragging && dock()
            if (!moved) { placePanel(); publishBounds() }
            !moved
        }
    }
    private fun dp(value: Int) = (value * service.resources.displayMetrics.density).roundToInt()
    private fun panelArrowDescription(expanded: Boolean): String {
        val action = if (expanded) "Collapse" else "Expand"
        val panelName = if (BuildConfig.HUMAN_GM_PREVIEW) "Live Coach" else "PlyNova Intelligence"
        return "$action $panelName"
    }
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
        val view = panel.takeUnless { inlinePanel }
        if (view != null && (!panelMeasured || view.width == 0 || view.height == 0)) return
        val second = view?.let {
            it.getLocationOnScreen(location)
            Rect(location[0] - margin, location[1] - margin,
                location[0] + it.width + margin, location[1] + it.height + margin)
        }
        if (current != epoch || bounds != lastBounds || second != lastPanel) {
            try {
                val request = JSONObject().put("command", "overlay_surfaces").put("epoch", current)
                    .put("controls", bounds.json()).put("panel", second?.json() ?: JSONObject.NULL)
                val reply = JSONObject(PlatformBridge.request(request.toString()))
                check(reply.optBoolean("ok")) { reply.optString("error") }
            }
            catch(error: Exception) {
                layoutPending=true
                if (current==PilotRuntime.captureEpoch) PilotRuntime.stopCapture("Floating controls lost capture mapping: ${error.message}")
                return
            }
            epoch = current
            lastBounds.set(bounds)
            lastPanel = second
        }
        layoutPending=false
    }
    private fun Rect.json() = org.json.JSONArray(listOf(left, top, right, bottom))

    private fun boardBounds(): PaneRect? {
        val board = state.optJSONObject("board") ?: return null
        val left = board.optDouble("left")
        val top = board.optDouble("top")
        val size = board.optDouble("size")
        if (!left.isFinite() || !top.isFinite() || !size.isFinite() || size <= 0) return null
        return PaneRect(left.roundToInt(), top.roundToInt(), (left + size).roundToInt(), (top + size).roundToInt())
    }

    private fun panelLocation(width: Int, height: Int): PaneRect? {
        val safe = usable()
        root.getLocationOnScreen(location)
        val controls = PaneRect(location[0], location[1], location[0] + root.width, location[1] + root.height)
        return placePerformance(PaneRect(safe.left, safe.top, safe.right, safe.bottom), controls,
            boardBounds(), width, height, dp(6))
    }

    private fun placePanel() {
        val view = panel ?: return
        val position = panelParams ?: return
        val target = panelLocation(position.width, position.height)
        if (target == null) {
            closePanel()
            showPerformance()
            return
        }
        if (position.x != target.left || position.y != target.top) {
            position.x = target.left
            position.y = target.top
            layoutPending = true
            panelMeasured = false
            windows.updateViewLayout(view, position)
        }
    }

    private fun showPerformance() {
        if (panel != null) { closePanel(); return }
        val width = dp(228)
        val regularHeight = dp(208)
        val compactHeight = dp(118)
        val full = boardBounds()?.let { panelLocation(width, regularHeight) }
        val compact = full ?: panelLocation(width, compactHeight)
        val presentation = OverlayIntelligence(service, full == null, ::closePanel, ::toggle,
            if (BuildConfig.HUMAN_GM_PREVIEW) ({ query ->
                PilotRuntime.sessionId()?.let { sessionId ->
                    PilotRuntime.commandFor(sessionId, "human_gm_live_coach", query)
                }
            }) else null,
            coachGuidance = compact != null && boardBounds() != null,
            coachInitiallyEnabled = coachEnabled,
            onCoachEnabledChange = { coachEnabled = it },
        )
        val view = presentation.view.apply { background = glass(14) }
        intelligence = presentation
        panel = view
        layoutPending = true
        panelMeasured = false
        if (compact == null) {
            inlinePanel = true
            root.addView(view, LinearLayout.LayoutParams(-1, dp(104)))
        } else {
            val layout = WindowManager.LayoutParams(width, if (full == null) compactHeight else regularHeight,
                params.type, params.flags, PixelFormat.TRANSLUCENT).apply {
                gravity = Gravity.TOP or Gravity.LEFT
                token = windowToken
                x = compact.left
                y = compact.top
            }
            panelParams = layout
            windows.addView(view, layout)
            view.viewTreeObserver.addOnPreDrawListener {
                panelMeasured = true
                publishBounds()
                true
            }
        }
        presentation.update(state)
        expand?.contentDescription = panelArrowDescription(true)
        animateRotation(expand, 180f)
        feedback(view, 180)
    }

    private fun closePanel() {
        val view = panel ?: return
        layoutPending = true
        panel = null
        intelligence?.closeCoach()
        intelligence = null
        panelParams = null
        panelMeasured = false
        if (inlinePanel) root.removeView(view) else windows.removeViewImmediate(view)
        inlinePanel = false
        expand?.contentDescription = panelArrowDescription(false)
        animateRotation(expand, 0f)
        root.post { publishBounds() }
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
                    target.drawableHotspotChanged(event.x, event.y)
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
                        if (state.optBoolean("busy")) command("stop")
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
            if (state.optBoolean("overlay_contrast"))
                intArrayOf(0xFF282137.toInt(), 0xFF12111A.toInt())
            else intArrayOf(0xF5262335.toInt(), 0xF212121C.toInt())).apply {
            cornerRadius = corner
        }
        val reflection = GradientDrawable(GradientDrawable.Orientation.TL_BR,
            intArrayOf(0x32FFFFFF, 0x08FFFFFF, 0x00FFFFFF)).apply {
            cornerRadius = corner
            setStroke(dp(1), 0x34FFFFFF)
        }
        return LayerDrawable(arrayOf(surface, reflection))
    }

    private fun ripple(normal: Int, active: Int = normal, radius: Int = 16): RippleDrawable {
        val inset = if (radius == 24) dp(2) else (dp(OverlayLayout.TOUCH) - dp(OverlayLayout.CAPSULE)) / 2
        fun tile(color: Int) = InsetDrawable(fill(color, radius), inset)
        val tiles = StateListDrawable().apply {
            addState(intArrayOf(-android.R.attr.state_enabled), tile(0xFF292D38.toInt()))
            addState(intArrayOf(android.R.attr.state_selected), tile(active))
            addState(intArrayOf(), tile(normal))
        }
        return RippleDrawable(ColorStateList.valueOf(0x45BBA6FF), tiles, tile(Color.WHITE))
    }

    private fun icon(resource: Int, description: String, action: () -> Unit): ImageButton =
        ImageButton(service).apply {
            setImageResource(resource)
            contentDescription = description
            tooltipTextCompat(description)
            scaleType = ImageView.ScaleType.CENTER_INSIDE
            setPadding(dp(14), dp(14), dp(14), dp(14))
            imageTintList = iconTint
            stateListAnimator = null
            background = ripple(TILE)
            setOnClickListener { action() }
        }

    private fun View.tooltipTextCompat(value: String) {
        if (Build.VERSION.SDK_INT >= 26) tooltipText = value
    }

    private fun animated() = state.optBoolean("overlay_animations", true) &&
        (Build.VERSION.SDK_INT < 26 || ValueAnimator.areAnimatorsEnabled())

    private fun animateRotation(view: View?, angle: Float) {
        if (view == null) return
        if (animated()) view.animate().rotation(angle).setDuration(200).start() else view.rotation = angle
    }

    private fun feedback(view: View?, duration: Long = 175) {
        if (view == null || !animated()) return
        view.animate().cancel()
        view.alpha = 0.78f
        view.scaleX = .87f
        view.scaleY = .87f
        view.animate().alpha(1f).scaleX(1f).scaleY(1f)
            .setInterpolator(DecelerateInterpolator()).setDuration(duration).start()
    }

    private fun command(name: String, values: JSONObject = JSONObject()): Boolean {
        return try {
            val next = PilotRuntime.action(name, values).getJSONObject("state")
            update(next)
            true
        } catch (error: Exception) {
            android.widget.Toast.makeText(service, error.message ?: "Command failed", android.widget.Toast.LENGTH_SHORT).show()
            false
        }
    }

    private fun toggle() {
        if (closed) return
        expanded = !expanded
        closePanel()
        preferences.edit().putBoolean("expanded", expanded).apply()
        layoutPending = true
        render()
        params.width = if (expanded) OverlayLayout.widthPx(dp(OverlayLayout.TOUCH)) else dp(OverlayLayout.TOUCH)
        windows.updateViewLayout(root, params)
        root.post { dock() }
    }

    private fun render() {
        sideFlip?.cancel()
        root.removeAllViews()
        bubble = null
        side = null
        reset = null
        expand = null
        play = null
        auto = null
        lastControls = null
        strip = null
        root.background = glass(if (expanded) 15 else 24)
        if (!expanded) renderBubble() else renderPanel()
        update(state)
        for (index in 0 until root.childCount) feedback(root.getChildAt(index), 200)
    }

    private fun renderBubble() {
        root.setPadding(0, 0, 0, 0)
        val control = icon(R.drawable.pn_stop, "Expand PlyNova controls") {}.apply {
            setPadding(dp(6), dp(6), dp(6), dp(6))
            scaleType = ImageView.ScaleType.FIT_CENTER
            background = ripple(TILE, ACTIVE, 24)
        }
        bubble = control
        draggable(control) { if (state.optBoolean("busy")) command("stop") else toggle() }
        root.addView(control, LinearLayout.LayoutParams(-1, dp(OverlayLayout.TOUCH)))
    }

    private fun panelRow(vararg controls: View): LinearLayout = LinearLayout(service).apply {
        gravity = Gravity.CENTER
        isBaselineAligned = false
        for (control in controls) addView(control, LinearLayout.LayoutParams(dp(OverlayLayout.TOUCH), dp(OverlayLayout.TOUCH)))
    }

    private fun renderPanel() {
        root.setPadding(0, 0, 0, 0)
        side = label().apply {
            isSingleLine = true
            compoundDrawablePadding = dp(1)
            setOnClickListener { switchSide() }
        }
        reset = icon(R.drawable.pn_reset, "Reset game") {
            when (recoveryAction()) {
                "capture" -> Toast.makeText(service, "Reconnect screen sharing in PlyNova", Toast.LENGTH_SHORT).show()
                "confirm_restart" -> command("confirm_restart")
                "reset_context" -> command("new_game")
                else -> if (inputReady()) command("reload_auto") else false
            }
            reset?.let { button ->
                if (animated()) button.animate().cancel()
                if (animated()) {
                    button.rotation = -50f
                    button.animate().rotation(0f).setDuration(240)
                        .setInterpolator(OvershootInterpolator(1.3f)).start()
                }
            }
        }.apply {
            setOnLongClickListener {
                if (state.optBoolean("new_game_hint")) command("dismiss_restart")
                else command("new_game")
                true
            }
        }
        val chevron = icon(R.drawable.pn_chevron, panelArrowDescription(false)) {}
        draggable(chevron) { showPerformance() }
        expand = chevron
        play = icon(R.drawable.pn_play, "Play next move") {
            if (operationActive()) command("stop")
            else if (inputReady()) command("play")
        }
        auto = icon(R.drawable.pn_nova, "Enable automatic moves") {
            if (operationActive()) command("stop")
            else if (inputReady() && command("set_auto", JSONObject().put("enabled", true))) {
                auto?.let { view ->
                    if (animated()) {
                        view.animate().cancel()
                        view.setImageResource(R.drawable.pn_spark)
                        view.rotation = -24f
                        view.animate().rotation(0f).setDuration(210).withEndAction {
                            view.setImageResource(R.drawable.pn_nova)
                        }.start()
                    }
                }
            }
        }.apply { background = ripple(TILE, ACTIVE) }
        root.addView(panelRow(checkNotNull(side), checkNotNull(reset), chevron))
        val minimise = icon(R.drawable.ic_overlay_minimise, "Minimise PlyNova controls") { toggle() }
        root.addView(panelRow(checkNotNull(play), checkNotNull(auto), minimise))
        strip = TextView(service).apply {
            isSingleLine = true
            ellipsize = TextUtils.TruncateAt.END
            textSize = 10f
            minHeight = dp(OverlayLayout.STATUS)
            setOnLongClickListener { toggle(); true }
            includeFontPadding = false
            gravity = Gravity.CENTER
            setTextColor(0xFFDFD9EE.toInt())
            setPadding(dp(2), 0, dp(2), 0)
        }.also { root.addView(it, LinearLayout.LayoutParams(-1, -2)) }
    }

    private fun operationActive() = state.optBoolean("auto_mode") ||
        state.optString("status") == "Stopping..." || state.optString("operation") in setOf("play", "auto", "scan", "reload_auto")

    private fun recoveryAction() = state.optString("recognition_action",
        if (state.optBoolean("turn_confirmed")) "reset" else "scan")

    private fun label() = Button(service).apply {
        isAllCaps = false
        includeFontPadding = false
        minWidth = 0
        minHeight = 0
        minimumWidth = 0
        minimumHeight = 0
        gravity = Gravity.CENTER
        stateListAnimator = null
        setPadding(dp(2), 0, dp(2), 0)
        setTypeface(null, Typeface.BOLD)
    }

    private fun switchSide() {
        val next = if (state.optString("color") == "w") "b" else "w"
        command("new_game", JSONObject().put("color", next))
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
    )

    fun invalidateCoachGuidance() { intelligence?.invalidateCoach() }

    fun update(snapshot: JSONObject) {
        if (closed) return
        val contrastChanged = state.optBoolean("overlay_contrast") != snapshot.optBoolean("overlay_contrast")
        state = snapshot
        if (contrastChanged) {
            root.background = glass(if (expanded) 15 else 24)
            panel?.background = glass(15)
        }
        val color = snapshot.optString("color")
        val busy = operationActive()
        val automatic = snapshot.optBoolean("auto_mode")
        val result = snapshot.optString("game_result", "").takeUnless { it == "null" }.orEmpty()
        val sharingReady = snapshot.optBoolean("automation_ready")
        val canPlay = !busy && (snapshot.optBoolean("auto_available") || snapshot.optBoolean("resume_available"))
        val current = Controls(color, busy, automatic, canPlay,
            automatic || canPlay, sharingReady, snapshot.optString("status"), result)
        val previous = lastControls
        intelligence?.update(state)
        val last = OverlayIntelligence.moves(state).lastOrNull()
        val message = when {
            snapshot.optBoolean("new_game_hint") -> "New game? · Confirm"
            snapshot.optBoolean("ponder_active") -> "Pondering"
            snapshot.optString("status") == "Stopping..." -> "Stopping"
            snapshot.optJSONObject("search_identity")?.optBoolean("live") == true -> "Thinking"
            snapshot.optString("operation") in setOf("scan", "recognition_auto") ||
                snapshot.optString("operation") == "reload_auto" && !automatic -> "Scanning"
            snapshot.optString("status").startsWith("Waiting") && busy -> "Waiting for opponent"
            recoveryAction() == "choose_resume_side" -> "Choose your side"
            recoveryAction() == "resume_on_turn" -> "Your turn & side at bottom? Play"
            recoveryAction() == "reset_context" -> "Position changed · Reset"
            recoveryAction() == "select_side" -> "Board detected · Choose side"
            recoveryAction() == "capture" -> "Sharing unavailable"
            recoveryAction() == "scan" && snapshot.optBoolean("recognition_paused") -> "Scans paused · Scan"
            recoveryAction() == "scan" -> "Board unconfirmed · Scan"
            else -> statusText(current)
        }
        strip?.let { label ->
            val line = listOfNotNull(last, message).joinToString(" · ")
            if (label.text != line) label.text = line
        }

        if (current.color != previous?.color) {
            if (previous == null || !animated()) updateSide(current.color)
            else flipSide(current.color)
        }
        lastControls = current

        bubble?.apply {
            setImageDrawable(if (busy) stopIcon else bubbleLogo)
            contentDescription = if (busy) "Stop operation" else "Expand PlyNova controls"
            isSelected = busy
        }
        side?.isEnabled = !busy
        reset?.apply {
            isEnabled = !busy
            val action = recoveryAction()
            val recovery = action !in setOf("reset", "reset_context")
            val glyph = if (recovery) R.drawable.pn_rescan else R.drawable.pn_reset
            if (tag != glyph) {
                setImageResource(glyph)
                tag = glyph
            }
            contentDescription = when (action) {
                "confirm_restart" -> "Confirm new game. Hold to dismiss"
                "reset_context" -> "Reset game to recognise a different position"
                "capture" -> "Reconnect screen sharing in PlyNova"
                else -> "Reload board and start Auto when confirmed. Hold to reset game"
            }
            tooltipTextCompat(contentDescription.toString())
            imageTintList = if (recovery) statusTint else iconTint
        }
        play?.apply {
            val stopping = busy || automatic
            isEnabled = stopping || current.canPlay
            if (previous == null || stopping != (previous.busy || previous.automatic)) {
                val nextIcon = if (stopping) R.drawable.pn_stop else R.drawable.pn_play
                val oldIcon = if (stopping) R.drawable.pn_play else R.drawable.pn_stop
                if (previous == null || !animated()) setImageResource(nextIcon)
                else {
                    val transition = TransitionDrawable(arrayOf(
                        checkNotNull(service.getDrawable(oldIcon)),
                        checkNotNull(service.getDrawable(nextIcon))
                    )).apply { isCrossFadeEnabled = true }
                    setImageDrawable(transition)
                    transition.startTransition(150)
                }
            }
            contentDescription = when {
                stopping -> "Stop operation"
                snapshot.optBoolean("resume_available") -> "Play from here on my turn with my side at the bottom"
                else -> "Play next move"
            }
            tooltipTextCompat(contentDescription.toString())
        }
        auto?.apply {
            isEnabled = busy || current.canAuto
            isSelected = automatic
            contentDescription = when {
                busy || automatic -> "Stop operation"
                snapshot.optBoolean("resume_available") -> "Start auto from here on my turn with my side at the bottom"
                else -> "Enable automatic moves"
            }
            tooltipTextCompat(contentDescription.toString())
        }
    }

    private fun flipSide(color: String) {
        val view = side ?: return
        sideFlip?.cancel()
        view.cameraDistance = dp(1400).toFloat()
        var swapped = false
        sideFlip = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = 235
            addUpdateListener {
                val progress = it.animatedValue as Float
                if (progress >= .5f && !swapped) {
                    updateSide(color)
                    swapped = true
                }
                view.rotationY = if (progress < .5f) -180f * progress else 180f * (1f - progress)
            }
            addListener(object : AnimatorListenerAdapter() {
                override fun onAnimationEnd(animation: Animator) {
                    if (!swapped) updateSide(color)
                    view.rotationY = 0f
                    sideFlip = null
                }
            })
        }
        sideFlip?.start()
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
                InsetDrawable(tile, dp(7), dp(7), dp(8), dp(8)), null)
            val piece = service.getDrawable(R.drawable.pn_knight)?.mutate()?.apply {
                setTint(ink)
                setBounds(0, 0, dp(12), dp(12))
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
        closePanel()
        closed = true
        windows.removeViewImmediate(root)
        if (epoch != 0L && epoch == PilotRuntime.captureEpoch) PlatformBridge.overlay(epoch, 0, 0, 0, 0, false)
        epoch = 0
    }

    private companion object {
        val TILE = 0xFF282638.toInt()
        val ACTIVE = 0xFF64489C.toInt()
    }
}
