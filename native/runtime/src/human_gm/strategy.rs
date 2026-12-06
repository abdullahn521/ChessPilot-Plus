//! Observable position features for the coach, not proof of a winning plan.
use crate::local_bullet::LocalPosition;
use chess::{Color, MoveGen, Piece, ALL_SQUARES};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Features {
    pub(crate) material: u16,
    pub(crate) centre_occupancy: u8,
    pub(crate) doubled_pawns: u8,
    pub(crate) isolated_pawns: u8,
    pub(crate) passed_pawns: u8,
    pub(crate) shield_pawns: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StrategyEvidence {
    pub(crate) white: Features,
    pub(crate) black: Features,
    pub(crate) side_to_move: Color,
    pub(crate) legal_move_count: usize,
}

pub(crate) fn inspect(position: &LocalPosition) -> StrategyEvidence {
    let board = position.board();
    let mut sides = [Features::default(); 2];
    let mut pawns = [Vec::<(usize, usize)>::new(), Vec::new()];
    for square in ALL_SQUARES {
        let (Some(color), Some(piece)) = (board.color_on(square), board.piece_on(square)) else {
            continue;
        };
        let side = color.to_index();
        let file = square.get_file().to_index();
        let rank = square.get_rank().to_index();
        let state = &mut sides[side];
        state.material += match piece {
            Piece::Pawn => 1, Piece::Knight | Piece::Bishop => 3,
            Piece::Rook => 5, Piece::Queen => 9, Piece::King => 0,
        };
        if matches!(file, 3 | 4) && matches!(rank, 3 | 4) {
            state.centre_occupancy += 1;
        }
        if piece == Piece::Pawn { pawns[side].push((file, rank)); }
    }
    for color in [Color::White, Color::Black] {
        let i = color.to_index();
        let mut files = [0u8; 8];
        let king = board.king_square(color);
        let king_rank = king.get_rank().to_index();
        let king_file = king.get_file().to_index();
        for &(file, rank) in &pawns[i] {
            files[file] += 1;
            let higher = |rank: usize, other: usize| {
                if color == Color::White { other > rank } else { other < rank }
            };
            if !pawns[1-i].iter().any(|&(f, r)| file.abs_diff(f) <= 1 && higher(rank, r)) {
                sides[i].passed_pawns += 1;
            }
            if file.abs_diff(king_file) <= 1 && rank.abs_diff(king_rank) == 1 && higher(king_rank, rank) {
                sides[i].shield_pawns += 1;
            }
        }
        for (file, &count) in files.iter().enumerate() {
            sides[i].doubled_pawns += count.saturating_sub(1);
            let adjacent = file.checked_sub(1).is_some_and(|f| files[f] > 0)
                || files.get(file + 1).is_some_and(|&n| n > 0);
            if !adjacent { sides[i].isolated_pawns += count; }
        }
    }
    StrategyEvidence { white: sides[Color::White.to_index()], black: sides[Color::Black.to_index()],
        side_to_move: board.side_to_move(), legal_move_count: MoveGen::new_legal(board).len() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn starting_material_and_centre_reflect_played_move() {
        let mut root = LocalPosition::from_fen(crate::recognition::INITIAL).unwrap();
        let a = inspect(&root);
        assert_eq!(a.white.material, 39);
        assert_eq!(a.white, a.black);
        assert_eq!(a.legal_move_count, 20);
        assert!(root.play("e2e4".parse().unwrap()));
        let b = inspect(&root);
        assert_eq!((b.white.centre_occupancy, b.black.centre_occupancy), (1, 0));
        assert_eq!(b.side_to_move, Color::Black);
    }

    #[test]
    fn counts_pawn_structure_without_calling_it_an_engine_score() {
        let p = LocalPosition::from_fen("7k/8/p7/1pP5/2P5/8/7P/7K w - - 0 1").unwrap();
        let s = inspect(&p);
        assert_eq!((s.white.doubled_pawns, s.white.isolated_pawns, s.white.shield_pawns), (1, 3, 1));
        assert_eq!(s.white.passed_pawns, 2);
    }
}
