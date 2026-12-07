//! UCI integration tests that drive the real binary over piped stdin/stdout.
//!
//! These catch defects that unit tests re-implementing the parsing cannot:
//! a `moves` token silently dropped by the FEN-field loop, and an even
//! depth falling through to a time budget.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const SEARCH_TIMEOUT: Duration = Duration::from_secs(30);

/// A live session with the engine binary.
struct Session {
    child: Option<Child>,
    rx: mpsc::Receiver<String>,
    stdin: std::process::ChildStdin,
}

impl Session {
    /// Spawns the engine with piped stdin and stdout.
    fn new() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_c4-e5-mate"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("failed to spawn engine");

        let stdout = child.stdout.take().expect("stdout was piped");
        let stdin = child.stdin.take().expect("stdin was piped");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(line) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            child: Some(child),
            rx,
            stdin,
        }
    }

    /// Writes one command line to the engine's stdin.
    fn send(&mut self, cmd: &str) {
        self.stdin
            .write_all(cmd.as_bytes())
            .expect("failed to write to engine stdin");
        self.stdin
            .write_all(b"\n")
            .expect("failed to write newline");
        self.stdin.flush().expect("failed to flush engine stdin");
    }

    /// Reads lines until one contains `needle`, returning everything read.
    /// Panics with the lines seen so far if `timeout` elapses first: a hang
    /// must fail loudly, since the test harness has no per-test timeout.
    fn read_until(&mut self, needle: &str, timeout: Duration) -> Vec<String> {
        let deadline = Instant::now() + timeout;
        let mut lines = Vec::new();
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match self.rx.recv_timeout(remaining) {
                Ok(line) => {
                    let matched = line.contains(needle);
                    lines.push(line);
                    if matched {
                        return lines;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        panic!("timed out waiting for {needle:?}; lines seen so far:\n{lines:#?}");
    }

    /// Sends `quit` and reaps the child.
    fn quit(mut self) {
        self.send("quit");
        if let Some(mut child) = self.child.take() {
            let _ = child.wait();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn handshake_is_well_formed() {
    let mut s = Session::new();
    s.send("uci");
    let lines = s.read_until("uciok", HANDSHAKE_TIMEOUT);
    s.quit();

    assert!(
        lines.iter().any(|l| l.starts_with("id name ")),
        "missing `id name` line; got {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("id author ")),
        "missing `id author` line; got {lines:?}"
    );
    for line in &lines {
        if line.starts_with("option") {
            assert!(
                line.starts_with("option name "),
                "malformed option line: {line:?}"
            );
        }
    }
}

#[test]
fn isready_answers_before_any_position() {
    let mut s = Session::new();
    s.send("isready");
    let lines = s.read_until("readyok", HANDSHAKE_TIMEOUT);
    s.quit();

    assert!(
        lines.iter().any(|l| l == "readyok"),
        "no readyok; got {lines:?}"
    );
}

#[test]
fn stub_fen_with_moves_applies_the_moves() {
    let mut s = Session::new();
    s.send("position fen 1B6/8/8/7p/8/8/P4K2/7k w moves a2a4 h5h4");
    s.send("go depth 15");
    let lines = s.read_until("bestmove", SEARCH_TIMEOUT);
    s.quit();

    assert!(
        lines.iter().any(|l| l.contains("score mate 7")),
        "expected `score mate 7`; got {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("bestmove a4a5")),
        "expected `bestmove a4a5`; got {lines:?}"
    );
}

#[test]
fn full_fen_with_moves_applies_the_moves() {
    let mut s = Session::new();
    s.send("position fen 1B6/8/8/7p/8/8/P4K2/7k w - - 0 1 moves a2a4 h5h4");
    s.send("go depth 15");
    let lines = s.read_until("bestmove", SEARCH_TIMEOUT);
    s.quit();

    assert!(
        lines.iter().any(|l| l.contains("score mate 7")),
        "expected `score mate 7`; got {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("bestmove a4a5")),
        "expected `bestmove a4a5`; got {lines:?}"
    );
}

#[test]
fn startpos_with_moves_applies_the_moves() {
    let mut s = Session::new();
    s.send("position startpos moves e2e4 e7e5 f1c4 b8c6 d1h5 g8f6");
    s.send("go mate 1");
    let lines = s.read_until("bestmove", SEARCH_TIMEOUT);
    s.quit();

    assert!(
        lines.iter().any(|l| l.contains("score mate 1")),
        "expected `score mate 1`; got {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("bestmove h5f7")),
        "expected `bestmove h5f7`; got {lines:?}"
    );
}

#[test]
fn even_depth_rounds_down() {
    let mut s = Session::new();
    s.send("position fen 8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1");
    s.send("go depth 24");
    let lines = s.read_until("bestmove", SEARCH_TIMEOUT);
    s.quit();

    assert!(
        lines
            .iter()
            .any(|l| l.contains("depth 24 rounded down to 23")),
        "expected a rounding message; got {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("score mate 4")),
        "expected `score mate 4`; got {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("bestmove d4d5")),
        "expected `bestmove d4d5`; got {lines:?}"
    );
}

#[test]
fn odd_depth_is_not_rounded() {
    let mut s = Session::new();
    s.send("position fen 8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1");
    s.send("go depth 7");
    let lines = s.read_until("bestmove", SEARCH_TIMEOUT);
    s.quit();

    assert!(
        !lines.iter().any(|l| l.contains("rounded down")),
        "unexpected rounding message; got {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("score mate 4")),
        "expected `score mate 4`; got {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("bestmove d4d5")),
        "expected `bestmove d4d5`; got {lines:?}"
    );
}

#[test]
fn multipv_reports_every_optimal_move_and_no_more() {
    let mut s = Session::new();
    s.send("setoption name MultiPV value 5");
    s.send("position fen 8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1");
    s.send("go mate 4");
    let lines = s.read_until("bestmove", SEARCH_TIMEOUT);
    s.quit();

    let multipv_lines: Vec<&String> = lines.iter().filter(|l| l.contains("multipv")).collect();
    assert_eq!(
        multipv_lines.len(),
        2,
        "expected exactly two multipv lines; got {lines:?}"
    );
    assert!(
        multipv_lines.iter().all(|l| l.contains("score mate 4")),
        "both multipv lines must carry `score mate 4`; got {lines:?}"
    );
    let pvs: Vec<String> = multipv_lines
        .iter()
        .map(|l| {
            l.rsplit_once(" pv ")
                .map(|(_, pv)| pv.to_string())
                .unwrap_or_default()
        })
        .collect();
    assert_ne!(
        pvs[0], pvs[1],
        "the two principal variations must differ; got {pvs:?}"
    );
    let bestmove_count = lines.iter().filter(|l| l.starts_with("bestmove")).count();
    assert_eq!(
        bestmove_count, 1,
        "expected exactly one bestmove line; got {lines:?}"
    );
}

#[test]
fn stop_during_infinite_returns_one_bestmove() {
    let mut s = Session::new();
    s.send("position fen 7q/1p1N3p/1pk1P1pr/1N3p2/1pP5/3p3p/3P1B1K/1bb2B2 w - - 0 1");
    s.send("go infinite");
    let searching = s.read_until("info depth 9", SEARCH_TIMEOUT);
    s.send("stop");
    let rest = s.read_until("bestmove", SEARCH_TIMEOUT);
    s.quit();

    let all: Vec<String> = searching.into_iter().chain(rest).collect();
    let bestmove_count = all.iter().filter(|l| l.starts_with("bestmove")).count();
    assert_eq!(
        bestmove_count, 1,
        "expected exactly one bestmove line; got {all:?}"
    );
}

/// Pins a reproducible crash: `stop` during a `go mate N` search once
/// panicked inside PV reconstruction instead of replying `bestmove`.
/// `panic = "abort"` made that kill the whole process — fatal for any
/// UCI GUI pressing Stop.
#[test]
fn stop_mid_mate_search_replies_with_bestmove_and_keeps_the_process_alive() {
    let mut s = Session::new();
    s.send("position fen 8/8/1R2p3/1B2P3/2N1P3/3pN1R1/3P1ppp/3K2kb w - -");
    s.send("go mate 8");
    let searching = s.read_until("info depth 13", SEARCH_TIMEOUT);
    s.send("stop");
    let rest = s.read_until("bestmove", SEARCH_TIMEOUT);

    assert!(
        s.child
            .as_mut()
            .expect("child still owned by the session")
            .try_wait()
            .expect("try_wait")
            .is_none(),
        "the engine process must still be alive after `stop`"
    );

    let all: Vec<String> = searching.into_iter().chain(rest).collect();
    let bestmove_count = all.iter().filter(|l| l.starts_with("bestmove")).count();
    assert_eq!(
        bestmove_count, 1,
        "expected exactly one bestmove line; got {all:?}"
    );
    s.quit();
}

#[test]
fn isready_answers_during_a_search() {
    let mut s = Session::new();
    s.send("position fen 7q/1p1N3p/1pk1P1pr/1N3p2/1pP5/3p3p/3P1B1K/1bb2B2 w - - 0 1");
    s.send("go infinite");
    let _ = s.read_until("info depth 7", SEARCH_TIMEOUT);
    s.send("isready");
    let ready = s.read_until("readyok", HANDSHAKE_TIMEOUT);
    s.send("stop");
    let _ = s.read_until("bestmove", SEARCH_TIMEOUT);
    s.quit();

    assert!(
        ready.iter().any(|l| l == "readyok"),
        "expected readyok during the search; got {ready:?}"
    );
}

/// Pins that closing stdin makes the engine exit instead of spinning on EOF.
#[test]
fn closed_stdin_exits_instead_of_spinning() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_c4-e5-mate"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn");
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(_status) = child.try_wait().expect("try_wait") {
            return;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("engine did not exit after stdin closed; it is spinning");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn invalid_fen_is_reported_and_does_not_crash() {
    let mut s = Session::new();
    s.send("position fen 8/8/8/8/8/8/8/8 w - - 0 1");
    let lines = s.read_until("info string", HANDSHAKE_TIMEOUT);
    s.send("isready");
    let ready = s.read_until("readyok", HANDSHAKE_TIMEOUT);
    s.quit();

    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("info string") && l.to_lowercase().contains("invalid fen")),
        "expected an `info string` mentioning the invalid FEN; got {lines:?}"
    );
    assert!(
        ready.iter().any(|l| l == "readyok"),
        "engine must still answer isready; got {ready:?}"
    );
}

/// Pins the illegal-move fix: `play_unchecked` on an unvalidated move used to
/// either panic (`e2e4 e7e5 e2e4`, no piece left on `e2`) or silently corrupt
/// the board (`a1a8`, blocked by the rook's own pawn); both must now report.
#[test]
fn illegal_move_is_reported_and_does_not_crash_or_corrupt() {
    let mut s = Session::new();

    s.send("position startpos moves e2e4 e7e5 e2e4");
    let lines = s.read_until("info string illegal move", HANDSHAKE_TIMEOUT);
    s.send("isready");
    let ready = s.read_until("readyok", HANDSHAKE_TIMEOUT);
    assert!(
        lines.iter().any(|l| l.contains("illegal move")),
        "expected an `info string illegal move` line for e2e4 e7e5 e2e4; got {lines:?}"
    );
    assert!(
        ready.iter().any(|l| l == "readyok"),
        "engine must still answer isready after a no-piece illegal move; got {ready:?}"
    );

    s.send("position startpos moves a1a8");
    let lines = s.read_until("info string illegal move", HANDSHAKE_TIMEOUT);
    s.send("isready");
    let ready = s.read_until("readyok", HANDSHAKE_TIMEOUT);
    s.quit();
    assert!(
        lines.iter().any(|l| l.contains("illegal move")),
        "expected an `info string illegal move` line for a1a8; got {lines:?}"
    );
    assert!(
        ready.iter().any(|l| l == "readyok"),
        "engine must still answer isready after a blocked illegal move; got {ready:?}"
    );
}
