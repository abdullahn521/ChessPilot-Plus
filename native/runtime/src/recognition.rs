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

#[derive(PartialEq, Debug)]
pub enum Restart {
    Confirm,
    Suggest,
    SuggestRestarted,
}

pub fn restart(terminal: bool, lost_board: bool, previous: &str) -> Restart {
    if terminal {
        Restart::Confirm
    } else if lost_board && irreversible(previous) {
        // A replay can return to the starting position after a brief obstruction.
        Restart::SuggestRestarted
    } else {
        Restart::Suggest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chesspilot_core::detection::{Detection, CHESSBOARD_CLASS_ID, CLASS_TO_FEN};

    fn raw(fen: &str) -> RawObservation {
        let detection = |x, y, size, class_id| Detection {
            x,
            y,
            width: size,
            height: size,
            class_id,
            confidence: 0.98,
        };
        let mut boxes = vec![detection(0.0, 0.0, 640.0, CHESSBOARD_CLASS_ID)];
        for (row, rank) in placement(fen).split('/').enumerate() {
            let mut column = 0;
            for piece in rank.chars() {
                if let Some(empty) = piece.to_digit(10) {
                    column += empty;
                } else {
                    let class = CLASS_TO_FEN
                        .iter()
                        .position(|value| *value == piece)
                        .unwrap();
                    boxes.push(detection(
                        f64::from(column) * 80.0 + 8.0,
                        row as f64 * 80.0 + 8.0,
                        64.0,
                        class as u8,
                    ));
                    column += 1;
                }
            }
        }
        RawObservation {
            boxes,
            source: crate::desktop::CaptureBounds {
                x: 0,
                y: 0,
                width: 640,
                height: 640,
            },
            captured_at: std::time::Instant::now(),
            inference_count: 1,
        }
    }

    #[test]
    fn trusts_both_initial_orientations_and_requires_a_match_midgame() {
        let normal = orient(&raw(INITIAL), None).unwrap().unwrap();
        assert_eq!(normal.1, Some(Color::White));
        let flipped = orient(&raw(&flip_board(INITIAL).unwrap()), None)
            .unwrap()
            .unwrap();
        assert_eq!(flipped.1, Some(Color::Black));
        assert_eq!(placement(&normal.0.fen), placement(&flipped.0.fen));

        let middle = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
        let rotated = raw(&flip_board(middle).unwrap());
        assert_eq!(orient(&rotated, None).unwrap().unwrap().1, None);
        assert_eq!(
            orient(&rotated, Some(middle)).unwrap().unwrap().1,
            Some(Color::Black)
        );
    }

    #[test]
    fn ambiguous_nonterminal_transitions_require_confirmation() {
        let progressed = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";
        assert_eq!(restart(false, false, progressed), Restart::Suggest);
        assert_eq!(restart(false, true, progressed), Restart::SuggestRestarted);
        assert_eq!(restart(true, false, INITIAL), Restart::Confirm);
        assert_eq!(restart(false, true, INITIAL), Restart::Suggest);
        assert_eq!(restart(false, true, ""), Restart::Suggest);
    }
}
