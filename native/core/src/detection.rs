//! Model class mappings and detection-to-board conversion.
use crate::{board::BoardGeometry, fen::flip_board, Color};

pub const CHESSBOARD_CLASS_ID: u8 = 12;
pub const CLASS_TO_FEN: [char; 12] = ['p', 'r', 'n', 'b', 'q', 'k', 'P', 'R', 'N', 'B', 'Q', 'K'];
pub const PROMOTION_PIECE_IDS: [u8; 4] = [10, 7, 9, 8];
pub const PROMOTION_PIECE_IDS_BLACK: [u8; 4] = [4, 1, 3, 2];

#[derive(Debug, Clone, Copy)]
pub struct Detection {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub confidence: f64,
    pub class_id: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DetectedBoard {
    pub geometry: BoardGeometry,
    pub fen: String,
}

#[derive(Debug, PartialEq)]
pub enum DetectionIssue {
    NoBoard,
    MultipleBoards(usize),
    InvalidGeometry,
    InvalidPiece,
    ConflictingSquares(usize),
    KingCount { white: usize, black: usize },
}

impl DetectionIssue {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoBoard => "board_absent",
            Self::MultipleBoards(_) => "multiple_boards",
            Self::InvalidGeometry => "invalid_board_geometry",
            Self::InvalidPiece => "invalid_piece_detection",
            Self::ConflictingSquares(_) => "conflicting_squares",
            Self::KingCount { white, black } if *white > 1 || *black > 1 => "duplicate_kings",
            Self::KingCount { .. } => "missing_king",
        }
    }
}

impl std::fmt::Display for DetectionIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoBoard => write!(f, "No board candidate found"),
            Self::MultipleBoards(count) => write!(f, "Multiple board candidates ({count})"),
            Self::InvalidGeometry => write!(f, "Board geometry is uncertain"),
            Self::InvalidPiece => write!(f, "Invalid piece detection"),
            Self::ConflictingSquares(count) => write!(f, "Pieces are uncertain on {count} squares"),
            Self::KingCount { white, black } => {
                write!(
                    f,
                    "King detections are uncertain (white={white}, black={black})"
                )
            }
        }
    }
}

pub fn get_fen_from_position(
    color: Color,
    boxes: &[Detection],
) -> Result<Option<DetectedBoard>, String> {
    match detect_board(color, boxes) {
        Ok(board) => Ok(Some(board)),
        Err(issue @ (DetectionIssue::InvalidGeometry | DetectionIssue::InvalidPiece)) => {
            Err(issue.to_string())
        }
        Err(_) => Ok(None),
    }
}

pub fn detect_board(color: Color, boxes: &[Detection]) -> Result<DetectedBoard, DetectionIssue> {
    let mut candidates = boxes.iter().filter(|b| b.class_id == CHESSBOARD_CLASS_ID);
    let board = candidates.next().ok_or(DetectionIssue::NoBoard)?;
    let other = candidates.count();
    if other > 0 {
        return Err(DetectionIssue::MultipleBoards(other + 1));
    }
    if !board.height.is_finite() || board.height <= 0.0 || !board.confidence.is_finite() {
        return Err(DetectionIssue::InvalidGeometry);
    }
    let geometry = BoardGeometry::new(board.x, board.y, board.width / 8.0)
        .map_err(|_| DetectionIssue::InvalidGeometry)?;
    let mut grid = [[' '; 8]; 8];
    let mut conflicts = [[false; 8]; 8];
    for b in boxes.iter().filter(|b| b.class_id != CHESSBOARD_CLASS_ID) {
        if [b.x, b.y, b.width, b.height, b.confidence]
            .iter()
            .any(|v| !v.is_finite())
            || b.width < 0.0
            || b.height < 0.0
        {
            return Err(DetectionIssue::InvalidPiece);
        }
        let col = ((b.x + b.width / 2.0 - board.x) / geometry.square_size).floor();
        let row = ((b.y + b.height / 2.0 - board.y) / geometry.square_size).floor();
        if !(0.0..8.0).contains(&col) || !(0.0..8.0).contains(&row) {
            continue;
        }
        let (col, row) = (col as usize, row as usize);
        let piece = *CLASS_TO_FEN
            .get(b.class_id as usize)
            .ok_or(DetectionIssue::InvalidPiece)?;
        let cell = &mut grid[row][col];
        conflicts[row][col] |= *cell != ' ' && *cell != piece;
        *cell = piece;
    }
    let conflict_count = conflicts.iter().flatten().filter(|&&value| value).count();
    if conflict_count > 0 {
        return Err(DetectionIssue::ConflictingSquares(conflict_count));
    }
    let white = grid.iter().flatten().filter(|&&p| p == 'K').count();
    let black = grid.iter().flatten().filter(|&&p| p == 'k').count();
    if white != 1 || black != 1 {
        return Err(DetectionIssue::KingCount { white, black });
    }
    let mut rows = Vec::new();
    for row in grid {
        let mut text = String::new();
        let mut empty = 0u8;
        for cell in row {
            if cell == ' ' {
                empty += 1;
            } else {
                if empty > 0 {
                    text.push(char::from(b'0' + empty));
                    empty = 0;
                }
                text.push(cell);
            }
        }
        if empty > 0 {
            text.push(char::from(b'0' + empty));
        }
        rows.push(text);
    }
    // The caller supplies active color; pixels alone do not establish move history.
    let mut fen = format!("{} {} - - 0 1", rows.join("/"), color.fen());
    if color == Color::Black {
        fen = flip_board(&fen).map_err(|_| DetectionIssue::InvalidPiece)?;
    }
    Ok(DetectedBoard { geometry, fen })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kings_orientation_confidence_and_missing_board() {
        let detection = |x, y, width, height, class_id| Detection {
            x,
            y,
            width,
            height,
            class_id,
            confidence: 0.95,
        };
        let mut boxes = vec![
            detection(0.0, 0.0, 800.0, 800.0, 12),
            detection(410.0, 10.0, 80.0, 80.0, 5),
            detection(410.0, 710.0, 80.0, 80.0, 11),
        ];
        assert_eq!(
            get_fen_from_position(Color::White, &boxes)
                .unwrap()
                .unwrap()
                .fen,
            "4k3/8/8/8/8/8/8/4K3 w - - 0 1"
        );
        assert_eq!(
            get_fen_from_position(Color::Black, &boxes)
                .unwrap()
                .unwrap()
                .fen,
            "3K4/8/8/8/8/8/8/3k4 b - - 0 1"
        );
        assert!(get_fen_from_position(Color::White, &[]).unwrap().is_none());
        boxes.push(Detection {
            confidence: 0.99,
            ..detection(410.0, 10.0, 80.0, 80.0, 4)
        });
        assert!(get_fen_from_position(Color::White, &boxes)
            .unwrap()
            .is_none());
    }

    #[test]
    fn ambiguous_candidates_and_missing_or_duplicate_kings_are_distinct() {
        let box_at = |x, y, size, class_id| Detection {
            x,
            y,
            width: size,
            height: size,
            confidence: 0.93,
            class_id,
        };
        let board = box_at(0.0, 0.0, 800.0, CHESSBOARD_CLASS_ID);
        let black = box_at(410.0, 10.0, 80.0, 5);
        let white = box_at(410.0, 710.0, 80.0, 11);
        assert_eq!(
            detect_board(Color::White, &[]),
            Err(DetectionIssue::NoBoard)
        );
        assert_eq!(
            detect_board(Color::White, &[board, white]),
            Err(DetectionIssue::KingCount { white: 1, black: 0 })
        );
        assert_eq!(
            detect_board(
                Color::White,
                &[board, white, black, box_at(510.0, 10.0, 80.0, 5)]
            ),
            Err(DetectionIssue::KingCount { white: 1, black: 2 })
        );
        assert_eq!(
            detect_board(
                Color::White,
                &[board, white, black, box_at(410.0, 10.0, 80.0, 4)]
            ),
            Err(DetectionIssue::ConflictingSquares(1))
        );
        assert_eq!(
            detect_board(
                Color::White,
                &[
                    board,
                    white,
                    black,
                    box_at(820.0, 0.0, 800.0, CHESSBOARD_CLASS_ID)
                ]
            ),
            Err(DetectionIssue::MultipleBoards(2))
        );
    }
}
