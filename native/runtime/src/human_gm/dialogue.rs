//! Evidence-locked follow-ups for the separately scheduled Coach. A provider
//! may select verified facts, but never supplies user-visible chess claims.
use crate::local_bullet::LocalPosition;
use std::collections::VecDeque;

const MAX_TURNS: usize = 8;
const MAX_QUESTION: usize = 512;
const MAX_FACTS: usize = 16;
const MAX_FACT_BYTES: usize = 384;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CoachTicket {
    game: u64,
    generation: u64,
    request: u64,
}

pub(crate) struct CoachTurn {
    pub(crate) question: String,
    pub(crate) answer: String,
}

#[derive(Default)]
pub(crate) struct CoachDialogue {
    game: Option<u64>,
    generation: u64,
    request: u64,
    position: Option<LocalPosition>,
    facts: Vec<String>,
    pending: Option<(CoachTicket, String)>,
    turns: VecDeque<CoachTurn>,
}

impl CoachDialogue {
    /// Snapshots arrive only from the deterministic chess/analysis layer.
    pub(crate) fn bind(&mut self, game: u64, position: &LocalPosition, facts: Vec<String>) {
        if self.game != Some(game) {
            self.turns.clear();
        }
        self.game = Some(game);
        self.generation = self.generation.wrapping_add(1);
        self.position = Some(position.clone());
        self.pending = None;
        self.facts = facts.into_iter().filter(|f| !f.is_empty() && f.len() <= MAX_FACT_BYTES)
            .take(MAX_FACTS).collect();
    }

    pub(crate) fn ask(&mut self, game: u64, position: &LocalPosition, question: &str)
        -> Option<CoachTicket>
    {
        let question = question.trim();
        if self.game != Some(game) || self.position.as_ref() != Some(position)
            || question.is_empty() || question.len() > MAX_QUESTION
        {
            return None;
        }
        self.request = self.request.wrapping_add(1);
        let ticket = CoachTicket { game, generation: self.generation, request: self.request };
        // A new question supersedes the previous unfinished request.
        self.pending = Some((ticket, question.into()));
        Some(ticket)
    }

    /// Only identifier selection is accepted from an untrusted local model.
    /// No prose, moves or numeric evaluations from the provider can escape.
    pub(crate) fn complete(&mut self, ticket: CoachTicket, provider_json: &str) -> Option<String> {
        if self.pending.as_ref().map(|(t, _)| *t) != Some(ticket) {
            return None;
        }
        let (_, question) = self.pending.take()?;
        let result = if provider_json.len() <= 1024 {
            serde_json::from_str::<Vec<usize>>(provider_json).ok()
                .filter(|ids| !ids.is_empty() && ids.len() <= 4 && ids.iter().all(|&i| i < self.facts.len()))
        } else { None };
        let mut used = [false; MAX_FACTS];
        let answer = if let Some(ids) = result {
            ids.into_iter().filter_map(|id| {
                if std::mem::replace(&mut used[id], true) { None } else { Some(self.facts[id].as_str()) }
            }).collect::<Vec<_>>().join(" ")
        } else {
            // Malformed provider output must not suppress deterministic facts.
            self.facts.first().cloned().unwrap_or_else(||
                "I don't have verified analysis for this position yet.".into())
        };
        if self.turns.len() == MAX_TURNS { self.turns.pop_front(); }
        self.turns.push_back(CoachTurn { question, answer: answer.clone() });
        Some(answer)
    }

    pub(crate) fn context(&self, ticket: CoachTicket) -> Option<(&str, &[String], &VecDeque<CoachTurn>)> {
        let (actual, question) = self.pending.as_ref()?;
        (*actual == ticket).then_some((question.as_str(), self.facts.as_slice(), &self.turns))
    }

    pub(crate) fn cancel(&mut self) {
        self.pending = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_verified_facts_can_reach_the_reader() {
        let root = LocalPosition::from_fen(crate::recognition::INITIAL).unwrap();
        let mut d = CoachDialogue::default();
        d.bind(1, &root, vec!["White to move.".into(), "Neither king is in check.".into()]);
        let t = d.ask(1, &root, "What could I play?").unwrap();
        assert_eq!(d.complete(t, "[1,0,1]").as_deref(), Some("Neither king is in check. White to move."));
        let t = d.ask(1, &root, "Is that mate?").unwrap();
        assert_eq!(d.complete(t, "{\"answer\":\"It is mate in five.\"}").as_deref(), Some("White to move."));
    }
    #[test]
    fn game_position_and_replacement_are_hard_boundaries() {
        let root = LocalPosition::from_fen(crate::recognition::INITIAL).unwrap();
        let mut next = root.clone();
        assert!(next.play("e2e4".parse().unwrap()));
        let mut d = CoachDialogue::default();
        d.bind(9, &root, vec!["White to move.".into()]);
        let old = d.ask(9, &root, "First").unwrap();
        let newer = d.ask(9, &root, "New").unwrap();
        assert!(d.complete(old, "[0]").is_none());
        assert!(d.complete(newer, "[0]").is_some());
        d.bind(9, &next, vec!["Black to move.".into()]);
        assert!(d.ask(9, &root, "Wrong board").is_none());
        let t = d.ask(9, &next, "Still same game?").unwrap();
        let (_, facts, turns) = d.context(t).unwrap();
        assert_eq!(facts[0], "Black to move.");
        assert_eq!(turns.front().unwrap().question, "New");
        assert_eq!(turns.front().unwrap().answer, "White to move.");
        d.bind(10, &root, vec![]);
        assert!(d.complete(t, "[0]").is_none());
        let t = d.ask(10, &root, "Fresh game?").unwrap();
        assert!(d.context(t).unwrap().2.is_empty());
        d.cancel();
        assert!(d.complete(t, "[]").is_none());
    }
}
