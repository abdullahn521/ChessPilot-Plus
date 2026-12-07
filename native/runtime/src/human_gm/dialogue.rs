//! Evidence-locked follow-ups for the separately scheduled Coach. A provider
//! may select verified facts, but never supplies user-visible chess claims.
use super::{
    coach::{challenge_hint, commentary, explain, CoachTopic, MoveAssessment},
    recovery::Challenge,
};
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
    fact_topics: Vec<CoachTopic>,
    last_topic: Option<CoachTopic>,
    pending: Option<(CoachTicket, String, Option<CoachTopic>)>,
    turns: VecDeque<CoachTurn>,
}

impl CoachDialogue {
    /// Snapshots arrive only from the deterministic chess/analysis layer.
    pub(crate) fn bind(&mut self, game: u64, position: &LocalPosition, facts: Vec<String>) {
        if self.game != Some(game) {
            self.turns.clear();
        }
        if self.game != Some(game) || self.position.as_ref() != Some(position) {
            self.last_topic = None;
        }
        self.fact_topics.clear();
        self.game = Some(game);
        self.generation = self.generation.wrapping_add(1);
        self.position = Some(position.clone());
        self.pending = None;
        self.facts = facts
            .into_iter()
            .filter(|f| !f.is_empty() && f.len() <= MAX_FACT_BYTES)
            .take(MAX_FACTS)
            .collect();
    }

    /// Build the current answer set only from confirmed position features and
    /// an independently verified previous-move assessment. No chess is
    /// inferred from the user's conversation.
    pub(crate) fn bind_grounded(
        &mut self,
        game: u64,
        position: &LocalPosition,
        previous: Option<&LocalPosition>,
        assessment: Option<&MoveAssessment>,
        challenge: Option<&Challenge>,
    ) {
        use CoachTopic::*;
        let facts = [
            (Position, explain(position, Position).text),
            (LastMove, previous.and_then(|before| commentary(before, position))
                .unwrap_or_else(|| explain(position, LastMove).text)),
            (Defences, explain(position, Defences).text),
            (Threats, explain(position, Threats).text),
            (Strategy, explain(position, Strategy).text),
            (Opening, explain(position, Opening).text),
            (Endgame, explain(position, Endgame).text),
            (Assessment, assessment.filter(|assessment|
                previous.is_some_and(|before| assessment.matches(game, before, position)))
                .map(|value| value.text.clone())
                .unwrap_or_else(|| "There is no same-position Stockfish comparison for the last move yet. I can't grade it from the move alone.".into())),
            (Recovery, challenge_hint(position, challenge)),
        ];
        let (topics, facts): (Vec<_>, Vec<_>) = facts
            .into_iter()
            .filter(|(_, fact)| !fact.is_empty() && fact.len() <= MAX_FACT_BYTES)
            .unzip();
        self.bind(game, position, facts);
        self.fact_topics = topics;
    }

    pub(crate) fn ask(
        &mut self,
        game: u64,
        position: &LocalPosition,
        question: &str,
    ) -> Option<CoachTicket> {
        let question = question.trim();
        if self.game != Some(game)
            || self.position.as_ref() != Some(position)
            || question.is_empty()
            || question.len() > MAX_QUESTION
        {
            return None;
        }
        self.request = self.request.wrapping_add(1);
        let ticket = CoachTicket {
            game,
            generation: self.generation,
            request: self.request,
        };
        // A new question supersedes the previous unfinished request.
        let topic = if self.fact_topics.is_empty() {
            None
        } else {
            question_topic(question)
                .or(self.last_topic)
                .or(Some(CoachTopic::Position))
        };
        self.pending = Some((ticket, question.into(), topic));
        Some(ticket)
    }

    /// Only identifier selection is accepted from an untrusted local model.
    /// No prose, moves or numeric evaluations from the provider can escape.
    pub(crate) fn complete(&mut self, ticket: CoachTicket, provider_json: &str) -> Option<String> {
        if self.pending.as_ref().map(|(t, _, _)| *t) != Some(ticket) {
            return None;
        }
        let (_, question, topic) = self.pending.take()?;
        self.last_topic = topic;
        let result = if provider_json.len() <= 1024 {
            serde_json::from_str::<Vec<usize>>(provider_json)
                .ok()
                .filter(|ids| {
                    !ids.is_empty() && ids.len() <= 4 && ids.iter().all(|&i| i < self.facts.len())
                })
        } else {
            None
        };
        let mut used = [false; MAX_FACTS];
        let answer = if let Some(ids) = result {
            ids.into_iter()
                .filter_map(|id| {
                    if std::mem::replace(&mut used[id], true) {
                        None
                    } else {
                        Some(self.facts[id].as_str())
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            // Malformed provider output must not suppress deterministic facts.
            topic
                .and_then(|topic| self.fact_topics.iter().position(|&actual| actual == topic))
                .and_then(|index| self.facts.get(index))
                .or_else(|| self.facts.first())
                .cloned()
                .unwrap_or_else(|| "I don't have verified analysis for this position yet.".into())
        };
        if self.turns.len() == MAX_TURNS {
            self.turns.pop_front();
        }
        self.turns.push_back(CoachTurn {
            question,
            answer: answer.clone(),
        });
        Some(answer)
    }

    pub(crate) fn context(
        &self,
        ticket: CoachTicket,
    ) -> Option<(&str, &[String], &VecDeque<CoachTurn>)> {
        let (actual, question, _) = self.pending.as_ref()?;
        (*actual == ticket).then_some((question.as_str(), self.facts.as_slice(), &self.turns))
    }

    pub(crate) fn cancel(&mut self) {
        self.pending = None;
    }
}

fn question_topic(question: &str) -> Option<CoachTopic> {
    use CoachTopic::*;
    // Match whole words so "checksums" and "positioning" do not match
    // as arbitrary substrings. Ambiguous follow-ups use the prior board topic.
    let lower = question.to_ascii_lowercase();
    let has = |word: &str| {
        lower
            .split(|c: char| !c.is_ascii_alphabetic())
            .any(|token| token == word)
    };
    if ["recovery", "recover", "recovering", "comeback", "challenge"]
        .iter()
        .any(|w| has(w))
    {
        Some(Recovery)
    } else if [
        "blunder",
        "mistake",
        "inaccuracy",
        "assessment",
        "grade",
        "bad",
        "good",
    ]
    .iter()
    .any(|w| has(w))
    {
        Some(Assessment)
    } else if [
        "defend",
        "defence",
        "defense",
        "check",
        "escape",
        "stalemate",
    ]
    .iter()
    .any(|w| has(w))
    {
        Some(Defences)
    } else if [
        "threat",
        "threats",
        "threatening",
        "tactic",
        "tactical",
        "capture",
        "captures",
        "mate",
        "checkmate",
        "fork",
    ]
    .iter()
    .any(|w| has(w))
    {
        Some(Threats)
    } else if ["opening", "development", "develop"].iter().any(|w| has(w)) {
        Some(Opening)
    } else if ["endgame", "promotion", "promote", "tablebase"]
        .iter()
        .any(|w| has(w))
    {
        Some(Endgame)
    } else if [
        "plan",
        "strategy",
        "strategic",
        "pawn",
        "pawns",
        "activity",
        "safety",
    ]
    .iter()
    .any(|w| has(w))
    {
        Some(Strategy)
    } else if ["last", "played", "captured", "castled"]
        .iter()
        .any(|w| has(w))
    {
        Some(LastMove)
    } else if ["turn", "position"].iter().any(|w| has(w)) {
        Some(Position)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_verified_facts_can_reach_the_reader() {
        let root = LocalPosition::from_fen(crate::recognition::INITIAL).unwrap();
        let mut d = CoachDialogue::default();
        d.bind(
            1,
            &root,
            vec!["White to move.".into(), "Neither king is in check.".into()],
        );
        let t = d.ask(1, &root, "What could I play?").unwrap();
        assert_eq!(
            d.complete(t, "[1,0,1]").as_deref(),
            Some("Neither king is in check. White to move.")
        );
        let t = d.ask(1, &root, "Is that mate?").unwrap();
        assert_eq!(
            d.complete(t, "{\"answer\":\"It is mate in five.\"}")
                .as_deref(),
            Some("White to move.")
        );
    }
    #[test]
    fn deterministic_questions_use_current_evidence_when_provider_is_absent() {
        let root = LocalPosition::from_fen(crate::recognition::INITIAL).unwrap();
        let mut next = root.clone();
        assert!(next.play("e2e4".parse().unwrap()));
        let mut d = CoachDialogue::default();
        d.bind_grounded(1, &next, Some(&root), None, None);
        let t = d.ask(1, &next, "What was the last move?").unwrap();
        assert_eq!(
            d.complete(t, "[]").as_deref(),
            Some("White moved the pawn from e2 to e4.")
        );
        let t = d.ask(1, &next, "Can you expand on that?").unwrap();
        assert_eq!(
            d.complete(t, "not a model").as_deref(),
            Some("White moved the pawn from e2 to e4.")
        );
        let t = d.ask(1, &next, "Was that a blunder?").unwrap();
        assert!(d.complete(t, "[]").unwrap().contains("can't grade it"));
        d.bind_grounded(2, &root, None, None, None);
        let t = d.ask(2, &root, "And that?").unwrap();
        assert_eq!(
            d.complete(t, "[]").as_deref(),
            Some("White to move. The king is not in check.")
        );
    }

    #[test]
    fn same_position_stockfish_assessment_does_not_cross_games() {
        use super::super::coach::{assess_move, ObjectiveEvidence};
        use crate::engine::Score;
        let root = LocalPosition::from_fen(crate::recognition::INITIAL).unwrap();
        let mut next = root.clone();
        let played = "d2d4".parse().unwrap();
        assert!(next.play(played));
        let assessment = assess_move(
            1,
            &root,
            played,
            &ObjectiveEvidence {
                session_id: 1,
                root: &root,
                completed_depth: 18,
                exact_scores: true,
                best_score: Score::Centipawns(40),
                played_score: Score::Centipawns(25),
                best_line: &["e2e4".parse().unwrap()],
                played_line: &[played],
            },
        )
        .unwrap();
        let mut d = CoachDialogue::default();
        d.bind_grounded(1, &next, Some(&root), Some(&assessment), None);
        let t = d.ask(1, &next, "Was that good?").unwrap();
        assert!(d.complete(t, "[]").unwrap().contains("15 centipawns"));
        d.bind_grounded(2, &next, Some(&root), Some(&assessment), None);
        let t = d.ask(2, &next, "Was that good?").unwrap();
        assert!(d.complete(t, "[]").unwrap().contains("can't grade it"));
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
