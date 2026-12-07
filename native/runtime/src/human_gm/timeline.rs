//! Transaction boundary for disclosed sparring. The caller supplies authoritative
//! game observations. This type never sends input or guesses a position.
use crate::local_bullet::LocalPosition;
use chess::{ChessMove, Color};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Ticket {
    generation: u64,
    revision: u64,
    serial: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Pending {
    Calculating(Ticket),
    AwaitingAcceptance(Ticket, ChessMove),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Observation {
    Unchanged,
    Confirmed(ChessMove),
    Invalidated,
}

#[derive(Default)]
pub(crate) struct MatchTimeline {
    generation: u64,
    revision: u64,
    serial: u64,
    position: Option<LocalPosition>,
    assigned_side: Option<Color>,
    pending: Option<Pending>,
}

impl MatchTimeline {
    pub(crate) fn start(&mut self, position: LocalPosition, side: Color) {
        self.stop();
        self.position = Some(position);
        self.assigned_side = Some(side);
    }

    pub(crate) fn stop(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.revision = 0;
        self.position = None;
        self.pending = None;
        self.assigned_side = None;
    }

    /// Exactly one outstanding decision or unacknowledged suggestion per turn.
    pub(crate) fn begin(&mut self) -> Option<(Ticket, LocalPosition)> {
        let position = self.position.as_ref()?;
        if self.pending.is_some() || self.assigned_side != Some(position.board().side_to_move()) {
            return None;
        }
        self.serial = self.serial.wrapping_add(1);
        let ticket = Ticket { generation: self.generation, revision: self.revision, serial: self.serial };
        self.pending = Some(Pending::Calculating(ticket));
        Some((ticket, position.clone()))
    }

    /// Result must match the job, the live clock and the exact board history.
    /// Returning true stages a move; it does not record a played move.
    pub(crate) fn stage(&mut self, ticket: Ticket, input: &LocalPosition, mv: ChessMove,
        deadline: Instant, now: Instant) -> bool {
        if self.pending != Some(Pending::Calculating(ticket)) {
            return false;
        }
        if now >= deadline || !self.position.as_ref().is_some_and(|p| p == input && p.is_legal(mv)) {
            self.pending = None;
            return false;
        }
        self.pending = Some(Pending::AwaitingAcceptance(ticket, mv));
        true
    }

    pub(crate) fn abandon(&mut self, ticket: Ticket) {
        if self.pending == Some(Pending::Calculating(ticket)) {
            self.pending = None;
        }
    }

    /// Apply only a trusted, fully reconstructed one-ply observation.
    /// Ambiguity stops this session rather than filling missing history.
    pub(crate) fn observe(&mut self, actual: &LocalPosition) -> Observation {
        let Some(prior) = self.position.as_ref() else {
            return Observation::Invalidated;
        };
        if actual == prior {
            return Observation::Unchanged;
        }
        let mut expected = prior.clone();
        let Some(&mv) = actual.history().last() else {
            self.stop();
            return Observation::Invalidated;
        };
        if !expected.play(mv) || &expected != actual {
            self.stop();
            return Observation::Invalidated;
        }
        if let Some(Pending::AwaitingAcceptance(_, planned)) = self.pending {
            if planned != mv {
                self.stop();
                return Observation::Invalidated;
            }
        }
        self.position = Some(expected);
        self.revision = self.revision.wrapping_add(1);
        self.pending = None;
        Observation::Confirmed(mv)
    }

    /// Fail closed if a submitted move cannot be confirmed. Explicitly restart
    /// with authoritative history before another attempt.
    pub(crate) fn acknowledge_timeout(&mut self, ticket: Ticket) {
        if matches!(self.pending, Some(Pending::AwaitingAcceptance(t, _)) if t == ticket) {
            self.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn start() -> (MatchTimeline, LocalPosition) {
        let root = LocalPosition::from_fen(crate::recognition::INITIAL).unwrap();
        let mut timeline = MatchTimeline::default();
        timeline.start(root.clone(), Color::White);
        (timeline, root)
    }

    fn move_to(p: &LocalPosition, mv: &str) -> LocalPosition {
        let mut next = p.clone();
        assert!(next.play(mv.parse().unwrap()));
        next
    }

    #[test]
    fn a_suggestion_does_not_advance_history_or_duplicate() {
        let (mut timeline, root) = start();
        let (ticket, p) = timeline.begin().unwrap();
        let mv = "e2e4".parse().unwrap();
        let now = Instant::now();
        let deadline = now + Duration::from_secs(1);
        assert!(timeline.stage(ticket, &p, mv, deadline, now));
        assert!(!timeline.stage(ticket, &p, mv, deadline, now));
        assert!(timeline.begin().is_none());
        assert_eq!(timeline.observe(&root), Observation::Unchanged);
        let advanced = move_to(&root, "e2e4");
        assert_eq!(timeline.observe(&advanced), Observation::Confirmed(mv));
        assert_eq!(timeline.observe(&advanced), Observation::Unchanged);
        assert!(timeline.begin().is_none());
        let reply = move_to(&advanced, "e7e5");
        assert!(matches!(timeline.observe(&reply), Observation::Confirmed(_)));
        assert!(timeline.begin().is_some());
    }

    #[test]
    fn expired_or_replaced_decisions_cannot_be_staged() {
        let (mut timeline, root) = start();
        let (old, _) = timeline.begin().unwrap();
        let now = Instant::now();
        assert!(!timeline.stage(old, &root, "e2e4".parse().unwrap(), now, now));
        let (new, _) = timeline.begin().unwrap();
        assert_ne!(old, new);
        timeline.start(root.clone(), Color::Black);
        assert!(!timeline.stage(new, &root, "e2e4".parse().unwrap(), now + Duration::from_secs(1), now));
        assert!(timeline.begin().is_none());
    }

    #[test]
    fn unexpected_or_missing_acknowledgement_stops_session() {
        for timeout in [false, true] {
            let (mut timeline, root) = start();
            let (ticket, _) = timeline.begin().unwrap();
            let now = Instant::now();
            assert!(timeline.stage(ticket, &root, "e2e4".parse().unwrap(), now + Duration::from_secs(1), now));
            if timeout {
                timeline.acknowledge_timeout(ticket);
            } else {
                assert_eq!(timeline.observe(&move_to(&root, "d2d4")), Observation::Invalidated);
            }
            assert!(timeline.begin().is_none());
        }
    }
}
