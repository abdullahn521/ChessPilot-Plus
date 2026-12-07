//! Observable position features for the coach, not proof of a winning plan.
use super::coach::CoachTopic;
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
    pub(crate) active_minors: u8,
    pub(crate) non_pawn_material: u16,
    pub(crate) open_rook_files: u8,
    pub(crate) king_friendly_neighbours: u8,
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
        let king = board.king_square(color);
        if file.abs_diff(king.get_file().to_index()) <= 1
            && rank.abs_diff(king.get_rank().to_index()) <= 1
            && piece != Piece::King
        {
            state.king_friendly_neighbours += 1;
        }
        if let Some(value) = match piece {
            Piece::Knight | Piece::Bishop => Some(3),
            Piece::Rook => Some(5),
            Piece::Queen => Some(9),
            _ => None,
        } {
            state.non_pawn_material += value;
        }
        let home_rank = if color == Color::White { 0 } else { 7 };
        if matches!(piece, Piece::Knight | Piece::Bishop) && rank != home_rank {
            state.active_minors += 1;
        }
        state.material += match piece {
            Piece::Pawn => 1,
            Piece::Knight | Piece::Bishop => 3,
            Piece::Rook => 5,
            Piece::Queen => 9,
            Piece::King => 0,
        };
        if matches!(file, 3 | 4) && matches!(rank, 3 | 4) {
            state.centre_occupancy += 1;
        }
        if piece == Piece::Pawn {
            pawns[side].push((file, rank));
        }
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
                if color == Color::White {
                    other > rank
                } else {
                    other < rank
                }
            };
            if !pawns[1 - i]
                .iter()
                .any(|&(f, r)| file.abs_diff(f) <= 1 && higher(rank, r))
            {
                sides[i].passed_pawns += 1;
            }
            if file.abs_diff(king_file) <= 1
                && rank.abs_diff(king_rank) == 1
                && higher(king_rank, rank)
            {
                sides[i].shield_pawns += 1;
            }
        }
        sides[i].open_rook_files = ALL_SQUARES
            .iter()
            .filter(|&&square| {
                board.piece_on(square) == Some(Piece::Rook)
                    && board.color_on(square) == Some(color)
                    && pawns.iter().all(|side| {
                        side.iter()
                            .all(|&(file, _)| file != square.get_file().to_index())
                    })
            })
            .map(|square| square.get_file().to_index())
            .fold(0u8, |mask, file| mask | (1u8 << file))
            .count_ones() as u8;
        for (file, &count) in files.iter().enumerate() {
            sides[i].doubled_pawns += count.saturating_sub(1);
            let adjacent = file.checked_sub(1).is_some_and(|f| files[f] > 0)
                || files.get(file + 1).is_some_and(|&n| n > 0);
            if !adjacent {
                sides[i].isolated_pawns += count;
            }
        }
    }
    StrategyEvidence {
        white: sides[Color::White.to_index()],
        black: sides[Color::Black.to_index()],
        side_to_move: board.side_to_move(),
        legal_move_count: MoveGen::new_legal(board).len(),
    }
}

pub(crate) fn describe(position: &LocalPosition, topic: CoachTopic) -> String {
    let evidence = inspect(position);
    let (side, own, other) = if evidence.side_to_move == Color::White {
        ("White", evidence.white, evidence.black)
    } else {
        ("Black", evidence.black, evidence.white)
    };
    match topic {
        CoachTopic::Opening => {
            if position.starting_fen() != crate::recognition::INITIAL
                || position.history().len() > 24
            {
                return "I can't identify a verified opening from this position. For a plan, we can look at the current pawn structure and piece activity instead.".into();
            }
            format!("From the confirmed opening position, {side} has {} minor pieces off the back rank and {} pieces on the four centre squares. A useful next question is which knight or bishop is still undeveloped. This is not an opening-book recommendation.",
                own.active_minors, own.centre_occupancy)
        }
        CoachTopic::Endgame => {
            if own.non_pawn_material + other.non_pawn_material > 20 {
                return "There are still substantial pieces on the board. I don't have a verified endgame result or tablebase on this position.".into();
            }
            format!("With little non-pawn material left, {side} has {} passed pawns and the other side has {}. A passed pawn has no opposing pawn ahead on its file or either adjacent file. Check whether the kings can reach the promotion route; this is not a tablebase result.",
                own.passed_pawns, other.passed_pawns)
        }
        _ => {
            let plan = if own.passed_pawns > 0 {
                "Check whether a passed pawn can advance safely."
            } else if own.shield_pawns < other.shield_pawns && other.non_pawn_material >= 10 {
                "Check the exposed squares near your king before committing more pieces."
            } else if own.active_minors < 2 && own.non_pawn_material >= 18 {
                "Look for a safe square to develop a knight or bishop."
            } else if own.open_rook_files > 0 {
                "See whether a rook can use its open file to enter the opposing position."
            } else if own.isolated_pawns > 0 {
                "Check whether an isolated pawn needs support or can advance safely."
            } else {
                "Compare legal checks and captures before choosing a plan."
            };
            format!("{side} has {} centre squares occupied, {} isolated pawns, {} pawns shielding the king and {} distinct open files with a rook. {plan} These are board features, not an engine evaluation.",
                own.centre_occupancy, own.isolated_pawns, own.shield_pawns, own.open_rook_files)
        }
    }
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
        assert_eq!(
            (
                s.white.doubled_pawns,
                s.white.isolated_pawns,
                s.white.shield_pawns
            ),
            (1, 3, 1)
        );
        assert_eq!(s.white.passed_pawns, 2);
    }
}
