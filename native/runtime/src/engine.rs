//! Persistent Stockfish UCI service.
use chesspilot_core::{
    board::fen_to_list,
    fen::{is_two_square_king_move, rook_move},
    notation::Move,
    validation::{did_castling_move, did_my_piece_move},
    Color,
};
use std::{
    collections::VecDeque,
    io::{self, BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
    pub handshake: Duration,
    pub search: Duration,
    pub stop: Duration,
}
impl Default for Timeouts {
    fn default() -> Self {
        Self {
            handshake: Duration::from_secs(10),
            search: Duration::from_secs(15),
            stop: Duration::from_secs(2),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Score {
    Centipawns(i32),
    Mate(i32),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    Depth,
    Time(u64),
    Adaptive { minimum_ms: u64, maximum_ms: u64 },
}

impl SearchMode {
    pub fn for_profile(profile: &str) -> Option<Self> {
        let (minimum_ms, maximum_ms) = match profile {
            "bullet" | "bullet_extreme" => (50, 250),
            "blitz" => (150, 1_000),
            "rapid" => (300, 3_000),
            _ => return None,
        };
        Some(Self::Adaptive {
            minimum_ms,
            maximum_ms,
        })
    }

    fn time_limit(self) -> Option<Duration> {
        match self {
            Self::Depth => None,
            Self::Time(ms) | Self::Adaptive { maximum_ms: ms, .. } => {
                Some(Duration::from_millis(ms))
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchMetrics {
    pub selective_depth: Option<u32>,
    pub nodes: Option<u64>,
    pub nps: Option<u64>,
    pub tablebase_hits: Option<u64>,
    pub engine_time_ms: Option<u64>,
    pub elapsed_ms: u64,
    pub requested_depth: Option<u32>,
    pub budget_ms: Option<u64>,
    pub principal_variation: Vec<String>,
    pub alternatives: Vec<serde_json::Value>,
    pub reason: &'static str,
}

impl SearchMetrics {
    pub fn snapshot(&self) -> serde_json::Value {
        serde_json::json!({
            "selective_depth": self.selective_depth,
            "nodes": self.nodes,
            "nps": self.nps,
            "tablebase_hits": self.tablebase_hits,
            "engine_time_ms": self.engine_time_ms,
            "elapsed_ms": (!self.reason.is_empty() || self.elapsed_ms > 0 || self.engine_time_ms.is_some()).then_some(self.elapsed_ms),
            "requested_depth": self.requested_depth,
            "budget_ms": self.budget_ms,
            "pv": self.principal_variation, "alternatives":self.alternatives,
            "reason": self.reason,
        })
    }

    fn update(&mut self, parts: &[&str]) {
        self.selective_depth = field(parts, "seldepth").or(self.selective_depth);
        self.nodes = field(parts, "nodes").or(self.nodes);
        self.nps = field(parts, "nps").or(self.nps);
        self.tablebase_hits = field(parts, "tbhits").or(self.tablebase_hits);
        self.engine_time_ms = field(parts, "time").or(self.engine_time_ms);
        if let Some(pv) = parts.iter().position(|part| *part == "pv") {
            self.principal_variation = parts[pv + 1..]
                .iter()
                .take(12)
                .take_while(|value| Move::parse(value).is_ok())
                .map(|value| (*value).to_owned())
                .collect();
        }
    }
}

#[derive(Default)]
struct Stability {
    depths: VecDeque<(u32, String, i32)>,
}

impl Stability {
    fn observe(&mut self, parts: &[&str]) {
        if parts.contains(&"bound")
            || parts.contains(&"upperbound")
            || parts.contains(&"lowerbound")
        {
            self.depths.clear();
            return;
        }
        let Some(depth) = field::<u32>(parts, "depth") else {
            return;
        };
        if self.depths.back().is_some_and(|(old, _, _)| *old >= depth) {
            return;
        }
        let (Some(root), Some(Score::Centipawns(score))) =
            (field::<String>(parts, "pv"), parse_score(parts))
        else {
            self.depths.clear();
            return;
        };
        if Move::parse(&root).is_err() {
            self.depths.clear();
            return;
        }
        if self.depths.len() == 3 {
            self.depths.pop_front();
        }
        self.depths.push_back((depth, root, score));
    }

    fn settled(&self) -> bool {
        let Some((_, root, _)) = self.depths.back() else {
            return false;
        };
        self.depths.len() == 3
            && self
                .depths
                .iter()
                .all(|(_, candidate, _)| candidate == root)
            && self
                .depths
                .iter()
                .map(|(_, _, score)| *score)
                .max()
                .unwrap()
                .abs_diff(
                    self.depths
                        .iter()
                        .map(|(_, _, score)| *score)
                        .min()
                        .unwrap(),
                )
                <= 25
    }
}

fn field<T: std::str::FromStr>(parts: &[&str], name: &str) -> Option<T> {
    parts
        .windows(2)
        .find(|pair| pair[0] == name)?
        .get(1)?
        .parse()
        .ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Analysis {
    pub best_move: Option<String>,
    pub updated_fen: Option<String>,
    pub score: Option<Score>,
    pub depth: u32,
    pub stopped: bool,
    pub metrics: SearchMetrics,
    pub ponder_move: Option<String>,
}

/// One owner serializes all engine IO; UI threads send commands to that owner.
pub struct EngineService {
    command: Command,
    options: Vec<String>,
    timeouts: Timeouts,
    process: Option<EngineProcess>,
    last_diagnostics: Vec<String>,
    pub mode: SearchMode,
    pub identity: Option<String>,
    pub network_name: Option<String>,
    pub startup_ms: Option<u64>,
    tuning: Option<(u32, u32, u32)>,
    practice_openings: VecDeque<(crate::local_bullet::LocalPosition, Analysis)>,
    ponder: Option<Ponder>,
    pub pondering_enabled: bool,
    pub ponder_hits: u32,
    pub ponder_misses: u32,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct PonderStatus {
    pub hits: u32,
    pub misses: u32,
    pub active: bool,
}
struct Ponder {
    before: String,
    expected: String,
    started: Instant,
}

impl EngineService {
    pub fn ponder_status(&self) -> PonderStatus {
        PonderStatus {
            hits: self.ponder_hits,
            misses: self.ponder_misses,
            active: self.ponder.is_some(),
        }
    }

    pub fn new(command: Command, options: Vec<String>, timeouts: Timeouts) -> io::Result<Self> {
        // Also validate programmatically supplied options at the protocol boundary.
        for option in &options {
            if option.contains(['\n', '\r', '\0']) {
                return Err(invalid("Engine options must be single lines"));
            }
        }
        crate::resources::engine_options(&options.join("\n"))?;
        Ok(Self {
            command,
            options,
            timeouts,
            process: None,
            last_diagnostics: Vec::new(),
            mode: SearchMode::Depth,
            identity: None,
            network_name: None,
            startup_ms: None,
            tuning: None,
            practice_openings: VecDeque::new(),
            ponder: None,
            pondering_enabled: false,
            ponder_hits: 0,
            ponder_misses: 0,
        })
    }
    pub fn initialize(&mut self, cancelled: &AtomicBool) -> io::Result<()> {
        if cancelled.load(Ordering::Acquire) {
            return Err(interrupted());
        }
        if let Some(process) = &mut self.process {
            if process.child.try_wait()?.is_none() {
                return Ok(());
            }
        }
        self.cleanup();
        let started = Instant::now();
        let mut process = EngineProcess::spawn(&mut self.command)?;
        log::info!(target:"engine","Stockfish started (PID {})",process.child.id());
        process.send("uci")?;
        let deadline = Instant::now() + self.timeouts.handshake;
        self.identity = None;
        self.network_name = None;
        loop {
            let line = process.receive_cancellable(deadline, cancelled)?;
            if let Some(name) = line.strip_prefix("id name ") {
                self.identity = Some(name.chars().take(120).collect());
            }
            if let Some(network) = line.strip_prefix("option name EvalFile type string default ") {
                self.network_name = display_network_name(network);
            }
            if line == "uciok" {
                break;
            }
        }
        for option in &self.options {
            process.send(option)?;
            if let Some(network) = option.strip_prefix("setoption name EvalFile value ") {
                self.network_name = display_network_name(network);
            }
        }
        if let Some((threads, hash, lines)) = self.tuning {
            Self::apply_tuning(&mut process, threads, hash, lines)?;
        }
        process.ready(self.timeouts.handshake, cancelled)?;
        self.startup_ms = Some(milliseconds(started.elapsed()));
        self.process = Some(process);
        log::info!(target:"engine","Stockfish UCI/config handshake ready");
        Ok(())
    }
    pub fn cleanup(&mut self) {
        self.practice_openings.clear();
        self.ponder = None;
        if let Some(process) = self.process.take() {
            log::debug!(target:"engine","Stopping Stockfish PID {}",process.child.id());
            let diagnostics = process.diagnostics.clone();
            drop(process);
            self.last_diagnostics = diagnostics
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .cloned()
                .collect();
        }
    }
    pub fn process_id(&self) -> Option<u32> {
        self.process.as_ref().map(|p| p.child.id())
    }
    pub fn diagnostics(&self) -> Vec<String> {
        self.process
            .as_ref()
            .map(|p| {
                p.diagnostics
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .iter()
                    .cloned()
                    .collect()
            })
            .unwrap_or_else(|| self.last_diagnostics.clone())
    }
    fn apply_tuning(
        process: &mut EngineProcess,
        threads: u32,
        hash: u32,
        lines: u32,
    ) -> io::Result<()> {
        for (name, value) in [
            ("Threads", threads.to_string()),
            ("Hash", hash.to_string()),
            ("MultiPV", lines.to_string()),
            ("Skill Level", "20".into()),
            ("UCI_LimitStrength", "false".into()),
        ] {
            process.send(&format!("setoption name {name} value {value}"))?;
        }
        Ok(())
    }

    pub fn tune(&mut self, threads: u32, hash: u32, cancelled: &AtomicBool) -> io::Result<()> {
        self.tune_analysis(threads, hash, 1, cancelled)
    }

    pub fn tune_analysis(
        &mut self,
        threads: u32,
        hash: u32,
        lines: u32,
        cancelled: &AtomicBool,
    ) -> io::Result<()> {
        if self.tuning == Some((threads, hash, lines)) {
            return Ok(());
        }
        self.clear_ponder()?;
        self.practice_openings.clear();
        self.tuning = Some((threads, hash, lines));
        if let Some(process) = &mut self.process {
            let result = Self::apply_tuning(process, threads, hash, lines)
                .and_then(|_| process.ready(self.timeouts.handshake, cancelled));
            if result.is_err() {
                self.cleanup();
            }
            result?;
        }
        Ok(())
    }

    pub fn clear_hash(&mut self, cancelled: &AtomicBool) -> io::Result<()> {
        self.clear_ponder()?;
        self.initialize(cancelled)?;
        let process = self.process.as_mut().expect("Initialized above");
        let result = process
            .send("setoption name Clear Hash")
            .and_then(|_| process.ready(self.timeouts.handshake, cancelled));
        if result.is_err() {
            self.cleanup();
        }
        result
    }

    pub fn begin_ponder(
        &mut self,
        before: &str,
        prediction: &str,
        cancelled: &AtomicBool,
    ) -> io::Result<()> {
        if !self.pondering_enabled {
            return Ok(());
        }
        self.clear_ponder()?;
        let legal = self.legal_moves(before, cancelled)?;
        if !legal.iter().any(|value| value == prediction) {
            return Ok(());
        }
        let process = self
            .process
            .as_mut()
            .expect("Legal moves initialized the engine");
        let expected =
            process.position_after(before, prediction, cancelled, self.timeouts.handshake)?;
        process.send(&format!("position fen {expected}"))?;
        process.send("go ponder")?;
        self.ponder = Some(Ponder {
            before: before.into(),
            expected,
            started: Instant::now(),
        });
        Ok(())
    }

    pub fn poll_ponder(&mut self) -> io::Result<()> {
        if self
            .ponder
            .as_ref()
            .is_some_and(|p| p.started.elapsed() >= Duration::from_millis(750))
        {
            self.clear_ponder()?;
        }
        Ok(())
    }

    pub fn clear_ponder(&mut self) -> io::Result<()> {
        if self.ponder.take().is_none() {
            return Ok(());
        }
        self.ponder_misses = self.ponder_misses.saturating_add(1);
        let Some(process) = &mut self.process else {
            return Ok(());
        };
        let result = process.send("stop").and_then(|_| {
            let deadline = Instant::now() + self.timeouts.stop.min(Duration::from_millis(250));
            while !process.receive(deadline)?.starts_with("bestmove ") {}
            Ok(())
        });
        if result.is_err() {
            self.cleanup();
        }
        result
    }

    pub fn get_best_move(
        &mut self,
        depth: u32,
        fen: &str,
        cancelled: &AtomicBool,
        mut progress: impl FnMut(u32, Option<Score>),
    ) -> io::Result<Analysis> {
        self.get_best_move_with_info(depth, fen, cancelled, |analysis| {
            progress(analysis.depth, analysis.score);
        })
    }

    pub fn get_best_move_with_info(
        &mut self,
        depth: u32,
        fen: &str,
        cancelled: &AtomicBool,
        mut progress: impl FnMut(&Analysis),
    ) -> io::Result<Analysis> {
        validate_fen(fen)?;
        if !(1..=128).contains(&depth) {
            return Err(invalid("Analysis depth must be between 1 and 128"));
        }
        if cancelled.load(Ordering::Acquire) {
            return Err(interrupted());
        }
        self.initialize(cancelled)?;
        if cancelled.load(Ordering::Acquire) {
            return Err(interrupted());
        }
        let ponder_hit = self.ponder.as_ref().is_some_and(|p| p.expected == fen);
        if ponder_hit {
            self.ponder = None;
            self.ponder_hits = self.ponder_hits.saturating_add(1);
        } else {
            self.clear_ponder()?;
        }
        let result = self.process.as_mut().expect("Initialized above").analyze(
            self.mode,
            ponder_hit,
            depth,
            fen,
            cancelled,
            &mut progress,
            self.timeouts,
            None,
        );
        if result.is_err() {
            self.cleanup();
        }
        result
    }
    /// Exact-history replies previously searched at a normal, full Bullet budget.
    /// Do not let low-clock, shallow or speculative analyses enter this cache.
    pub(crate) fn practice_reply(
        &mut self,
        position: &crate::local_bullet::LocalPosition,
        budget: Duration,
        cancelled: &AtomicBool,
    ) -> io::Result<(Analysis, bool)> {
        if cancelled.load(Ordering::Acquire) {
            return Err(interrupted());
        }
        let opening = position.history().len() <= 16;
        if opening {
            if let Some((_, analysis)) = self
                .practice_openings
                .iter()
                .rev()
                .find(|(key, _)| key == position)
            {
                if analysis
                    .best_move
                    .as_deref()
                    .and_then(|mv| mv.parse().ok())
                    .is_some_and(|mv| position.is_legal(mv))
                {
                    return Ok((analysis.clone(), true));
                }
            }
        }
        let analysis = self.search_local(position, budget, cancelled)?;
        if opening
            && budget == Duration::from_millis(250)
            && analysis.depth >= 18
            && analysis
                .best_move
                .as_deref()
                .and_then(|mv| mv.parse().ok())
                .is_some_and(|mv| position.is_legal(mv))
        {
            if self.practice_openings.len() == 128 {
                self.practice_openings.pop_front();
            }
            self.practice_openings
                .push_back((position.clone(), analysis.clone()));
        }
        Ok((analysis, false))
    }

    /// Local-only search with full legal move history. The local board owns state
    /// commitment, so this skips the engine's secondary FEN request and ready barrier.
    pub fn search_local(
        &mut self,
        position: &crate::local_bullet::LocalPosition,
        budget: Duration,
        cancelled: &AtomicBool,
    ) -> io::Result<Analysis> {
        if budget.is_zero() || budget > Duration::from_millis(250) {
            return Err(invalid(
                "Local Bullet budget must be greater than zero and at most 250 ms",
            ));
        }
        if cancelled.load(Ordering::Acquire) {
            return Err(interrupted());
        }
        self.clear_ponder()?;
        self.initialize(cancelled)?;
        if cancelled.load(Ordering::Acquire) {
            return Err(interrupted());
        }
        let result = self.process.as_mut().expect("Initialized above").analyze(
            SearchMode::Time(milliseconds(budget).max(1)),
            false,
            1,
            position.starting_fen(),
            cancelled,
            &mut |_| {},
            self.timeouts,
            Some(position.history()),
        );
        if result.is_err() {
            self.cleanup();
        }
        result
    }

    /// Stockfish's depth-one perft lists legal moves without running an evaluation search.
    pub fn legal_moves(&mut self, fen: &str, cancelled: &AtomicBool) -> io::Result<Vec<String>> {
        self.clear_ponder()?;
        validate_fen(fen)?;
        if cancelled.load(Ordering::Acquire) {
            return Err(interrupted());
        }
        self.initialize(cancelled)?;
        let result = self
            .process
            .as_mut()
            .expect("Initialized above")
            .legal_moves(fen, cancelled, self.timeouts.handshake);
        if result.is_err() {
            self.cleanup();
        }
        result
    }
    /// Return full metadata only for one legal ply whose complete placement matches the observation.
    pub fn reconcile_reply(
        &mut self,
        before: &str,
        observed: &str,
        cancelled: &AtomicBool,
    ) -> io::Result<Option<String>> {
        if let Some(ponder) = self.ponder.as_ref() {
            if !cancelled.load(Ordering::Acquire)
                && ponder.before == before
                && placement(&ponder.expected) == placement(observed)
            {
                return Ok(Some(ponder.expected.clone()));
            }
            self.clear_ponder()?;
        }
        validate_fen(before)?;
        validate_fen(observed)?;
        if cancelled.load(Ordering::Acquire) {
            return Err(interrupted());
        }
        if placement(before) == placement(observed) {
            return Ok(None);
        }
        let moves = self.legal_moves(before, cancelled)?;
        let color =
            Color::parse(before.split_whitespace().nth(1).unwrap()).map_err(|e| invalid(&e))?;
        let result = (|| {
            let mut matched = None;
            for value in moves {
                let side =
                    is_two_square_king_move(&value, before, color).map_err(|e| invalid(&e))?;
                let fits = if let Some(side) = side {
                    did_castling_move(color, before, observed, &value, rook_move(color, side))
                } else {
                    did_my_piece_move(color, before, observed, &value)
                }
                .map_err(|e| invalid(&e))?;
                if !fits {
                    continue;
                }
                let process = self.process.as_mut().expect("Initialized above");
                let fen =
                    process.position_after(before, &value, cancelled, self.timeouts.handshake)?;
                process.ready(self.timeouts.handshake, cancelled)?;
                if placement(&fen) == placement(observed) {
                    if matched.is_some() {
                        return Ok(None);
                    }
                    matched = Some(fen);
                }
            }
            if cancelled.load(Ordering::Acquire) {
                return Err(interrupted());
            }
            Ok(matched)
        })();
        if result.is_err() {
            self.cleanup();
        }
        result
    }
}

struct EngineProcess {
    child: Child,
    input: Option<ChildStdin>,
    output: Option<Receiver<io::Result<String>>>,
    readers: Vec<JoinHandle<()>>,
    diagnostics: Arc<Mutex<VecDeque<String>>>,
}
impl EngineProcess {
    fn spawn(command: &mut Command) -> io::Result<Self> {
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = command.spawn()?;
        let input = child.stdin.take();
        let stdout = child.stdout.take().expect("Piped stdout");
        let stderr = child.stderr.take().expect("Piped stderr");
        let (tx, rx) = mpsc::sync_channel(256);
        let diagnostics = Arc::new(Mutex::new(VecDeque::new()));
        let mut process = Self {
            child,
            input,
            output: Some(rx),
            readers: Vec::new(),
            diagnostics: diagnostics.clone(),
        };
        process.readers.push(
            thread::Builder::new()
                .name("stockfish-stdout".into())
                .spawn(move || {
                    let mut reader = BufReader::new(stdout);
                    loop {
                        let line = read_line(&mut reader);
                        if let Ok(text) = &line {
                            log::debug!(target:"stockfish.stdout","{text}");
                        }
                        let done = line.is_err();
                        if tx.send(line).is_err() || done {
                            break;
                        }
                    }
                })?,
        );
        process.readers.push(
            thread::Builder::new()
                .name("stockfish-stderr".into())
                .spawn(move || {
                    let mut reader = BufReader::new(stderr);
                    while let Ok(line) = read_line(&mut reader) {
                        log::warn!(target:"stockfish.stderr","{line}");
                        let mut log = diagnostics.lock().unwrap_or_else(|e| e.into_inner());
                        if log.len() == 64 {
                            log.pop_front();
                        }
                        log.push_back(line);
                    }
                })?,
        );
        Ok(process)
    }
    fn send(&mut self, command: &str) -> io::Result<()> {
        log::debug!(target:"stockfish.stdin","{command}");
        let input = self
            .input
            .as_mut()
            .ok_or_else(|| invalid("Engine input closed"))?;
        writeln!(input, "{command}")?;
        input.flush()
    }
    fn receive(&self, deadline: Instant) -> io::Result<String> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(timeout());
        }
        match self
            .output
            .as_ref()
            .expect("Live receiver")
            .recv_timeout(remaining)
        {
            Ok(line) => {
                let line = line?;
                if line.contains("CRITICAL ERROR:") {
                    return Err(invalid(&line));
                }
                Ok(line)
            }
            Err(RecvTimeoutError::Timeout) => Err(timeout()),
            Err(RecvTimeoutError::Disconnected) => Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Stockfish output closed",
            )),
        }
    }
    fn wait_for(
        &self,
        expected: &str,
        duration: Duration,
        cancelled: &AtomicBool,
    ) -> io::Result<()> {
        let deadline = Instant::now() + duration;
        loop {
            if self.receive_cancellable(deadline, cancelled)? == expected {
                return Ok(());
            }
        }
    }
    fn ready(&mut self, duration: Duration, cancelled: &AtomicBool) -> io::Result<()> {
        self.send("isready")?;
        self.wait_for("readyok", duration, cancelled)
    }
    fn receive_cancellable(&self, deadline: Instant, cancelled: &AtomicBool) -> io::Result<String> {
        loop {
            if cancelled.load(Ordering::Acquire) {
                return Err(interrupted());
            }
            match self.receive(deadline.min(Instant::now() + Duration::from_millis(25))) {
                Err(error)
                    if error.kind() == io::ErrorKind::TimedOut && Instant::now() < deadline =>
                {
                    continue
                }
                result => return result,
            }
        }
    }
    fn legal_moves(
        &mut self,
        fen: &str,
        cancelled: &AtomicBool,
        duration: Duration,
    ) -> io::Result<Vec<String>> {
        if cancelled.load(Ordering::Acquire) {
            return Err(interrupted());
        }
        self.send(&format!("position fen {fen}"))?;
        self.send("go perft 1")?;
        let deadline = Instant::now() + duration;
        let mut moves = Vec::new();
        loop {
            let line = self.receive_cancellable(deadline, cancelled)?;
            if let Some(count) = line.strip_prefix("Nodes searched:") {
                if count.trim().parse::<usize>().ok() != Some(moves.len()) {
                    return Err(invalid("Legal move count disagrees with perft output"));
                }
                self.ready(duration, cancelled)?;
                return Ok(moves);
            }
            if line.is_empty() || line.starts_with("info ") {
                continue;
            }
            let (value, count) = line
                .split_once(':')
                .ok_or_else(|| invalid("Expected Stockfish legal move output"))?;
            Move::parse(value).map_err(|e| invalid(&e))?;
            if count.trim() != "1" || moves.len() >= 256 || moves.iter().any(|m| m == value) {
                return Err(invalid("Invalid or duplicated legal move output"));
            }
            moves.push(value.to_owned());
        }
    }
    fn position_after(
        &mut self,
        fen: &str,
        value: &str,
        cancelled: &AtomicBool,
        duration: Duration,
    ) -> io::Result<String> {
        if cancelled.load(Ordering::Acquire) {
            return Err(interrupted());
        }
        self.send(&format!("position fen {fen} moves {value}"))?;
        self.send("d")?;
        let deadline = Instant::now() + duration;
        let mut updated = None;
        loop {
            let line = self.receive_cancellable(deadline, cancelled)?;
            if let Some(fen) = line.strip_prefix("Fen:") {
                validate_fen(fen.trim())?;
                updated = Some(fen.trim().to_owned());
            }
            if line.starts_with("Checkers:") {
                return updated.ok_or_else(|| invalid("Engine omitted updated FEN"));
            }
        }
    }
    fn analyze(
        &mut self,
        mode: SearchMode,
        ponder_hit: bool,
        depth: u32,
        fen: &str,
        cancelled: &AtomicBool,
        progress: &mut impl FnMut(&Analysis),
        timeouts: Timeouts,
        local_history: Option<&[chess::ChessMove]>,
    ) -> io::Result<Analysis> {
        if !ponder_hit {
            if let Some(moves) = local_history.filter(|moves| !moves.is_empty()) {
                use std::fmt::Write as _;
                let mut position = format!("position fen {fen} moves");
                for mv in moves {
                    let _ = write!(&mut position, " {mv}");
                }
                self.send(&position)?;
            } else {
                self.send(&format!("position fen {fen}"))?;
            }
        }
        let budget = mode.time_limit();
        let started = Instant::now();
        // Allow time for bestmove to travel through stdout before the client deadline.
        let reserve = Duration::from_millis(12);
        let soft_stop = budget.map_or(timeouts.search, |limit| limit.saturating_sub(reserve));
        if ponder_hit {
            self.send("ponderhit")?;
        } else {
            match budget {
                Some(_) => self.send(&format!("go movetime {}", milliseconds(soft_stop).max(1)))?,
                None => self.send(&format!("go depth {depth}"))?,
            }
        }
        let mut deadline = started + soft_stop;
        let mut stability = Stability::default();
        let mut analysis = Analysis {
            best_move: None,
            updated_fen: None,
            score: None,
            depth: 0,
            stopped: false,
            metrics: SearchMetrics {
                requested_depth: budget.is_none().then_some(depth),
                budget_ms: budget.map(milliseconds),
                reason: "complete",
                ..SearchMetrics::default()
            },
            ponder_move: None,
        };
        loop {
            let now = Instant::now();
            let reason = if cancelled.load(Ordering::Acquire) {
                Some("cancelled")
            } else if now >= deadline {
                Some("budget")
            } else if matches!(mode, SearchMode::Adaptive { minimum_ms, .. }
                if now.duration_since(started) >= Duration::from_millis(minimum_ms) && stability.settled())
            {
                Some("stable")
            } else {
                None
            };
            if let Some(reason) = reason.filter(|_| !analysis.stopped) {
                self.send("stop")?;
                analysis.stopped = true;
                // The move budget limits thinking. UCI requires us to consume
                // bestmove after stop before issuing another search on this process.
                deadline = now + timeouts.stop;
                analysis.metrics.reason = reason;
            }
            if analysis.stopped && now >= deadline {
                return Err(timeout());
            }
            let poll = deadline.min(now + Duration::from_millis(5));
            let line = match self.receive(poll) {
                Err(error)
                    if error.kind() == io::ErrorKind::TimedOut
                        && (!analysis.stopped || Instant::now() < deadline) =>
                {
                    continue
                }
                result => result?,
            };
            let parts: Vec<_> = line.split_whitespace().collect();
            if parts.first() == Some(&"info") {
                if parts.get(1) == Some(&"string") {
                    continue;
                }
                let variant = field::<usize>(&parts, "multipv").unwrap_or(1);
                if variant != 1 {
                    if (2..=3).contains(&variant) {
                        let mut metrics = SearchMetrics::default();
                        metrics.update(&parts);
                        if let Some(depth) = field::<u32>(&parts, "depth")
                            .filter(|_| !metrics.principal_variation.is_empty())
                        {
                            let index = variant - 2;
                            if analysis.metrics.alternatives.len() <= index {
                                analysis
                                    .metrics
                                    .alternatives
                                    .resize(index + 1, serde_json::Value::Null);
                            }
                            analysis.metrics.alternatives[index] = serde_json::json!({
                                "index":variant,"depth":depth,"pv":metrics.principal_variation,
                            });
                        }
                    }
                    continue;
                }
                stability.observe(&parts);
                if let Some(d) = field(&parts, "depth") {
                    analysis.depth = d
                }
                if let Some(score) = parse_score(&parts) {
                    analysis.score = Some(score)
                }
                analysis.metrics.update(&parts);
                if analysis.depth > 0 {
                    analysis.metrics.elapsed_ms = milliseconds(started.elapsed());
                    progress(&analysis);
                }
            }
            if parts.first() == Some(&"bestmove") {
                let value = *parts
                    .get(1)
                    .ok_or_else(|| invalid("Missing bestmove value"))?;
                if value != "(none)" && value != "0000" {
                    Move::parse(value).map_err(|e| invalid(&e))?;
                    analysis.best_move = Some(value.into());
                    analysis.ponder_move = field::<String>(&parts, "ponder")
                        .filter(|value| Move::parse(value).is_ok());
                }
                break;
            }
        }
        analysis.metrics.elapsed_ms = milliseconds(started.elapsed());
        if cancelled.load(Ordering::Acquire) {
            return Err(interrupted());
        }
        if local_history.is_none() {
            if let Some(value) = &analysis.best_move {
                analysis.updated_fen =
                    Some(self.position_after(fen, value, cancelled, timeouts.handshake)?);
            }
            self.ready(timeouts.handshake, cancelled)?;
        }
        Ok(analysis)
    }
}
impl Drop for EngineProcess {
    fn drop(&mut self) {
        let _ = self.send("quit");
        self.input.take();
        self.output.take(); // Unblock a stdout reader waiting on a full channel.
        let deadline = Instant::now() + Duration::from_millis(200);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                _ if Instant::now() >= deadline => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
                _ => thread::sleep(Duration::from_millis(5)),
            }
        }
        for reader in self.readers.drain(..) {
            let _ = reader.join();
        }
    }
}
// UCI reports the configured network filename, not whether inference has
// measured or confirmed its numerical behavior. Never expose local paths.
fn display_network_name(value: &str) -> Option<String> {
    let name = value.trim().rsplit(['/', '\\']).next()?;
    (!name.is_empty() && name.len() <= 128 && name != "<empty>"
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
        .then(|| name.to_owned())
}

#[cfg(test)]
#[test]
fn network_metadata_displays_basename_only_counts_no_unknown_value() {
    assert_eq!(display_network_name("/private/nn-test.nnue").as_deref(),Some("nn-test.nnue"));
    assert_eq!(display_network_name(r"C:\private\net.nnue").as_deref(),Some("net.nnue"));
    assert!(display_network_name("<empty>").is_none());
    assert!(display_network_name("foo
bar").is_none());
}

fn milliseconds(duration: Duration) -> u64 {
    duration.as_millis().min(u64::MAX as u128) as u64
}
fn placement(fen: &str) -> &str {
    fen.split_whitespace().next().unwrap_or("")
}
fn read_line(reader: &mut impl BufRead) -> io::Result<String> {
    let mut line = String::new();
    let size = reader.take(16 * 1024).read_line(&mut line)?;
    if size == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Stockfish exited before its response",
        ));
    }
    if size == 16 * 1024 && !line.ends_with('\n') {
        return Err(invalid("Engine output line exceeded limit"));
    }
    Ok(line.trim().to_owned())
}
fn parse_score(parts: &[&str]) -> Option<Score> {
    let p = parts.windows(3).find(|p| p[0] == "score")?;
    match p[1] {
        "cp" => Some(Score::Centipawns(p[2].parse().ok()?)),
        "mate" => Some(Score::Mate(p[2].parse().ok()?)),
        _ => None,
    }
}
pub(crate) fn validate_fen(fen: &str) -> io::Result<()> {
    if fen.contains(['\n', '\r', '\0']) {
        return Err(invalid("FEN must be a single line"));
    }
    let fields: Vec<_> = fen.split_whitespace().collect();
    if fields.len() != 6 {
        return Err(invalid("Expected six FEN fields"));
    }
    let board = fen_to_list(fen).map_err(|e| invalid(&e))?;
    if board.iter().filter(|&&p| p == 'K').count() != 1
        || board.iter().filter(|&&p| p == 'k').count() != 1
    {
        return Err(invalid("Expected one king per color"));
    }
    if !matches!(fields[1], "w" | "b")
        || !(fields[2] == "-" || fields[2].chars().all(|c| "KQkq".contains(c)))
    {
        return Err(invalid("Invalid FEN side/castling fields"));
    }
    if fields[3] != "-"
        && (chesspilot_core::board::algebraic_to_index(fields[3]).is_err()
            || !matches!(fields[3].as_bytes().get(1), Some(b'3' | b'6')))
    {
        return Err(invalid("Invalid en-passant square"));
    }
    if fields[4].parse::<u32>().is_err() || fields[5].parse::<u32>().ok().is_none_or(|n| n == 0) {
        return Err(invalid("Invalid FEN counters"));
    }
    Ok(())
}
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}
fn timeout() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "Stockfish response timed out")
}
fn interrupted() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "Analysis cancelled")
}

/// Exact same-root Stockfish evidence for the disclosed Human GM review tool.
/// A separate short-lived UCI process cannot change Standard Chess or Maia.
#[cfg(any(test, feature = "human-gm-preview"))]
pub(crate) fn review_exact_pair(
    command: Command,
    root: &crate::local_bullet::LocalPosition,
    played: chess::ChessMove,
    cancelled: &AtomicBool,
) -> io::Result<(u32, (Score, Vec<chess::ChessMove>), (Score, Vec<chess::ChessMove>))> {
    use std::fmt::Write as _;
    if !root.is_legal(played) { return Err(invalid("Reviewed move is not legal")); }
    let count = chess::MoveGen::new_legal(root.board()).len();
    let mut engine = EngineService::new(command, vec![], Timeouts {
        handshake: Duration::from_secs(3), search: Duration::from_secs(8), stop: Duration::from_secs(1),
    })?;
    engine.tune_analysis(1, 24, count as u32, cancelled)?;
    engine.initialize(cancelled)?;
    if !engine.identity.as_ref().is_some_and(|name| name.to_ascii_lowercase().contains("stockfish")) {
        return Err(invalid("The objective review engine did not identify itself as Stockfish"));
    }
    let process = engine.process.as_mut().expect("initialized");
    let mut position = format!("position fen {}", root.starting_fen());
    if !root.history().is_empty() {
        position.push_str(" moves");
        for mv in root.history() { let _ = write!(position, " {mv}"); }
    }
    process.send(&position)?;
    process.send("go depth 12")?;
    let deadline = Instant::now() + engine.timeouts.search;
    let mut depth_twelve: Vec<Option<(Score, Vec<chess::ChessMove>)>> = vec![None; count];
    loop {
        let line = process.receive_cancellable(deadline, cancelled)?;
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.first() == Some(&"bestmove") {
            let best = depth_twelve.first().and_then(Clone::clone).ok_or_else(|| invalid("No exact depth-12 best line"))?;
            if best.1.first().map(ToString::to_string).as_deref() != parts.get(1).copied() {
                return Err(invalid("Stockfish best move does not match the completed iteration"));
            }
            if depth_twelve.iter().any(Option::is_none) {
                return Err(invalid("Stockfish did not finish every legal candidate at depth 12"));
            }
            let chosen = depth_twelve.into_iter().flatten().find(|(_,pv)| pv.first() == Some(&played))
                .ok_or_else(||invalid("No exact depth-12 line for the reviewed move"))?;
            return Ok((12, best, chosen));
        }
        if let Some((index, score, pv)) = exact_review_line(&parts, count) {
            depth_twelve[index] = Some((score, pv));
        }
    }
}

#[cfg(any(test, feature = "human-gm-preview"))]
fn exact_review_line(parts: &[&str], count: usize) -> Option<(usize, Score, Vec<chess::ChessMove>)> {
    if parts.first() != Some(&"info") || parts.get(1) == Some(&"string")
        || field::<u32>(parts, "depth")? != 12
        || parts.iter().any(|v| matches!(*v, "lowerbound" | "upperbound" | "bound")) {
        return None;
    }
    let index = field::<usize>(parts, "multipv").unwrap_or(1).checked_sub(1)?;
    if index >= count { return None; }
    let start = parts.iter().position(|v| *v == "pv")? + 1;
    let pv: Vec<chess::ChessMove> = parts.get(start..)?.iter().take(12)
        .map(|v| v.parse()).collect::<Result<_,_>>().ok()?;
    (!pv.is_empty()).then_some((index, parse_score(parts)?, pv))
}

#[cfg(all(test, feature = "human-gm-preview"))]
#[test]
fn objective_review_accepts_only_exact_completed_depth() {
    let parse = |line: &str| exact_review_line(&line.split_whitespace().collect::<Vec<_>>(), 2);
    assert!(parse("info depth 12 multipv 2 score cp 12 pv e2e4 e7e5").is_some());
    assert!(parse("info depth 12 multipv 2 score cp 12 lowerbound pv e2e4").is_none());
    assert!(parse("info depth 11 multipv 2 score cp 12 pv e2e4").is_none());
    assert!(parse("info depth 12 multipv 3 score cp 12 pv e2e4").is_none());
    assert!(parse("info depth 12 multipv 2 score cp 12 pv whatever").is_none());
}
