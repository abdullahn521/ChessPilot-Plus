//! Opt-in Recovery Challenge content, isolated from ordinary Human GM games.
//! The UI must display the practice disclosure and require an explicit choice
//! before it constructs a challenge position.

use crate::local_bullet::LocalPosition;
use chess::ChessMove;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Goal {
    HoldDraw,
    ForceMate,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Challenge {
    pub(crate) id: &'static str,
    pub(crate) title: &'static str,
    pub(crate) fen: &'static str,
    pub(crate) disadvantage: &'static str,
    pub(crate) goal: Goal,
    pub(crate) resource_uci: &'static str,
    pub(crate) hint: &'static str,
    pub(crate) explanation: &'static str,
}

pub(crate) const DISCLOSURE: &str =
    "Recovery Challenge: a deliberately disadvantaged practice position, not a normal match.";

pub(crate) const CHALLENGES: &[Challenge] = &[
    Challenge {
        id: "knight-fork-to-draw",
        title: "Trade the queen for a draw",
        fen: "4k3/7q/8/3N4/8/8/8/K7 w - - 0 1",
        disadvantage: "White has a knight against a queen.",
        goal: Goal::HoldDraw,
        resource_uci: "d5f6",
        hint: "Can the knight give check and attack the queen at the same time?",
        explanation: "Nf6+ checks the king on e8 and attacks the queen on h7. Every legal reply \
                      moves the king. Nxh7 then leaves only a king and knight against a king, \
                      so neither side can checkmate.",
    },
    Challenge {
        id: "back-rank-counterplay",
        title: "Spot the back-rank counterattack",
        fen: "6k1/5ppp/1q6/8/8/8/8/K3R3 w - - 0 1",
        disadvantage: "White has just a rook; Black has a queen and three extra pawns.",
        goal: Goal::ForceMate,
        resource_uci: "e1e8",
        hint: "Black's three pawns limit the king's escape. Can a rook reach the back rank?",
        explanation: "Re8 is checkmate. The rook controls the eighth rank, Black's own pawns \
                      occupy the king's other escape squares, and the queen on b6 cannot \
                      capture the rook or interpose.",
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Attempt {
    WrongPosition,
    IllegalMove,
    FeaturedResource { explanation: &'static str },
    OtherLegal { hint: &'static str },
}

pub(crate) fn by_id(id: &str) -> Option<&'static Challenge> {
    CHALLENGES.iter().find(|challenge| challenge.id == id)
}

impl Challenge {
    pub(crate) fn position(&self) -> Result<LocalPosition, &'static str> {
        LocalPosition::from_fen(self.fen).ok_or("Invalid curated challenge position")
    }

    /// Classify an attempt only against the curated starting position. This
    /// function never plays a move or declares an unanalysed alternative bad.
    pub(crate) fn evaluate(&self, actual: &LocalPosition, mv: ChessMove) -> Attempt {
        if self.position().ok().as_ref() != Some(actual) {
            return Attempt::WrongPosition;
        }
        if !actual.is_legal(mv) {
            return Attempt::IllegalMove;
        }
        if self.resource_uci.parse::<ChessMove>().ok() == Some(mv) {
            return Attempt::FeaturedResource {
                explanation: self.explanation,
            };
        }
        Attempt::OtherLegal { hint: self.hint }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chess::{BoardStatus, Color, MoveGen};

    #[test]
    fn challenge_choice_is_disclosed_and_assessment_binds_to_start() {
        assert!(DISCLOSURE.contains("deliberately disadvantaged"));
        assert!(by_id("unknown").is_none());
        for c in CHALLENGES {
            assert_eq!(by_id(c.id).unwrap().fen, c.fen);
            let mut p = c.position().unwrap();
            let featured = c.resource_uci.parse().unwrap();
            assert_eq!(p.board().side_to_move(), Color::White);
            assert_eq!(
                c.evaluate(&p, featured),
                Attempt::FeaturedResource { explanation: c.explanation },
            );
            let alternative = MoveGen::new_legal(p.board())
                .find(|&candidate| candidate != featured)
                .unwrap();
            assert_eq!(c.evaluate(&p, alternative), Attempt::OtherLegal { hint: c.hint });
            assert_eq!(c.evaluate(&p, "a1a8".parse().unwrap()), Attempt::IllegalMove);
            assert!(p.play(featured));
            assert_eq!(c.evaluate(&p, featured), Attempt::WrongPosition);
        }
    }

    #[test]
    fn knight_fork_can_draw_against_every_legal_reply() {
        let c = by_id("knight-fork-to-draw").unwrap();
        assert_eq!(c.goal, Goal::HoldDraw);
        let mut p = c.position().unwrap();
        assert!(p.play(c.resource_uci.parse().unwrap()));
        assert_eq!(p.board().checkers().popcnt(), 1);
        let replies: Vec<_> = MoveGen::new_legal(p.board()).collect();
        assert!(!replies.is_empty());
        for reply in replies {
            let mut line = p.clone();
            assert!(line.play(reply));
            assert!(line.play("f6h7".parse().unwrap()));
            // Bare kings and one knight is a dead position by insufficient material.
            assert_eq!(line.board().combined().popcnt(), 3);
        }
    }

    #[test]
    fn back_rank_move_is_immediate_checkmate() {
        let c = by_id("back-rank-counterplay").unwrap();
        assert_eq!(c.goal, Goal::ForceMate);
        let mut p = c.position().unwrap();
        assert!(p.play(c.resource_uci.parse().unwrap()));
        assert_eq!(p.board().status(), BoardStatus::Checkmate);
    }
}
