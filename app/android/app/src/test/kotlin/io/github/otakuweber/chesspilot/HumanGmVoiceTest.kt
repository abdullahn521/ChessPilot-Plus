package io.github.otakuweber.chesspilot

import org.junit.Assert.*
import org.junit.Test

class HumanGmVoiceTest {
    @Test fun `voice starts muted and explicit opt-in replays current text`() {
        val state = HumanGmVoiceState()
        state.moveTo("game:1/ply:0")
        val initial = state.remember("game:1/ply:0", "Control the center.")!!
        assertFalse(state.maySpeak(initial))
        assertNull(state.replay())
        state.mute(false)
        assertSame(initial, state.replay())
        state.mute(true)
        assertFalse(state.maySpeak(initial))
    }

    @Test fun `changed game or position drops speech and stale microphone callbacks`() {
        val state = HumanGmVoiceState()
        state.mute(false)
        state.moveTo("game:1/ply:0")
        val original = state.remember("game:1/ply:0", "Develop a knight.")!!
        val microphone = state.startListening("game:1/ply:0")!!
        assertFalse(state.maySpeak(original))
        assertNull(state.startListening("game:1/ply:0"))
        state.moveTo("game:2/ply:0")
        assertFalse(state.maySpeak(original))
        assertFalse(state.finishListening(microphone))
        assertNull(state.remember("game:1/ply:0", "Stale."))
        assertNull(state.replay())
        val next = state.startListening("game:2/ply:0")!!
        assertFalse(state.finishListening(microphone))
        assertTrue(state.finishListening(next))
        assertFalse(state.finishListening(next))
    }

    @Test fun `interrupt drops old dictation even in the same position`() {
        val state = HumanGmVoiceState()
        state.moveTo("game:1/ply:0")
        val old = state.startListening("game:1/ply:0")!!
        state.stopListening()
        val current = state.startListening("game:1/ply:0")!!
        assertFalse(state.finishListening(old))
        assertTrue(state.finishListening(current))
    }

    @Test fun `new commentary replaces rather than queues speech`() {
        val state = HumanGmVoiceState()
        state.mute(false)
        state.moveTo("same-position")
        val first = state.remember("same-position", "  First  ")!!
        val replacement = state.remember("same-position", "Second")!!
        assertEquals("First", first.text)
        assertFalse(state.maySpeak(first))
        assertTrue(state.maySpeak(replacement))
        assertSame(replacement, state.replay())
        state.moveTo(null)
        assertFalse(state.maySpeak(replacement))
    }
}
