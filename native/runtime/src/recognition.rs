use crate::desktop::RawObservation;
use chesspilot_core::{
    detection::{get_fen_from_position, DetectedBoard},
    fen::flip_board,
    Color,
};

pub const INITIAL: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

pub fn placement(fen: &str) -> &str {
    fen.split_ascii_whitespace().next().unwrap_or_default()
}

pub fn orient(
    raw: &RawObservation,
    confirmed: Option<&str>,
) -> Result<Option<(DetectedBoard, Option<Color>)>, String> {
    let Some(mut board) = get_fen_from_position(Color::White, &raw.boxes)? else {
        return Ok(None);
    };
    let rotated = flip_board(&board.fen)?;
    let trusted = |fen: &str| {
        placement(fen) == placement(INITIAL)
            || confirmed.is_some_and(|value| placement(value) == placement(fen))
    };
    let orientation = match (trusted(&board.fen), trusted(&rotated)) {
        (true, false) => Some(Color::White),
        (false, true) => {
            board.fen = rotated;
            Some(Color::Black)
        }
        _ => None,
    };
    Ok(Some((board, orientation)))
}

// Castling, pawn advancement and captures cannot be undone by another legal move.
pub fn irreversible(fen: &str) -> bool {
    let mut fields = fen.split_ascii_whitespace();
    let pieces = fields.next().unwrap_or_default();
    let rights = fields.nth(1).unwrap_or_default();
    if pieces.is_empty() {
        return false;
    }
    pieces.matches(|c: char| c.is_ascii_alphabetic()).count() < 32
        || rights != "KQkq"
        || pieces.split('/').nth(1) != Some("pppppppp")
        || pieces.split('/').nth(6) != Some("PPPPPPPP")
}

pub fn can_reset(terminal: bool, lost_board: bool, previous: &str) -> bool {
    terminal || (lost_board && irreversible(previous))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguous_nonterminal_transitions_require_confirmation() {
        let progressed = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";
        assert!(!can_reset(false, false, progressed));
        assert!(can_reset(false, true, progressed));
        assert!(can_reset(true, false, INITIAL));
        assert!(!can_reset(false, true, INITIAL));
        assert!(!can_reset(false, true, ""));
    }
}
