//! Cross-checks the engine against an independent reference solver.
//!
//! The reference is a plain full-width recursive search with a straightforward
//! memo, written independently of the engine's search. Agreement on a large
//! sample therefore validates the engine's depth-keyed memo and line
//! enumeration against a simple oracle. Each position is checked twice — once
//! with the unbounded memo and once with `--memo-mb 0`, the minimum 16-slot
//! table, which is far smaller than the search and so forces a victim choice
//! on nearly every insert — because eviction must only cost time and never
//! change an answer.
//!
//! The sample sizes below are kept small enough for a normal `cargo test`.
//! Raise them when changing the search: 20000 scattered and 3000 playout
//! positions run in about five minutes and have both been verified clean.

extern crate c4_e5_mate;
use c4_e5_mate::mate_finder::position::Position;
use cozy_chess::{Board, BoardBuilder, Color, GameStatus, Move, Piece};
use std::collections::HashMap;

/// Independent reference solver. `mating` is the side trying to mate, which is
/// whichever side is to move at the root. Returns the distance to mate in
/// plies, or None if there is no forced mate within `depth` plies.
fn eval(
    b: &Board,
    mating: Color,
    depth: usize,
    memo: &mut HashMap<(u64, usize), Option<usize>>,
) -> Option<usize> {
    let our_turn = b.side_to_move() == mating;
    match b.status() {
        // The side to move is checkmated. Only a mated defender is a solution;
        // if the mating side is mated, the line is lost, not won.
        GameStatus::Won => return if our_turn { None } else { Some(0) },
        GameStatus::Drawn => return None,
        GameStatus::Ongoing => {}
    }
    if depth == 0 {
        return None;
    }
    let key = (b.hash(), depth);
    if let Some(v) = memo.get(&key) {
        return *v;
    }
    let mut kids = Vec::new();
    b.generate_moves(|ms| {
        for m in ms {
            let mut c = b.clone();
            c.play_unchecked(m);
            kids.push(c);
        }
        false
    });
    let r = if our_turn {
        kids.iter()
            .filter_map(|c| eval(c, mating, depth - 1, memo))
            .min()
            .map(|d| d + 1)
    } else {
        let vals: Vec<Option<usize>> = kids
            .iter()
            .map(|c| eval(c, mating, depth - 1, memo))
            .collect();
        if vals.iter().all(|v| v.is_some()) {
            vals.iter().map(|v| v.unwrap()).max().map(|d| d + 1)
        } else {
            None
        }
    };
    memo.insert(key, r);
    r
}

fn lines(
    b: &Board,
    mating: Color,
    to_mate: usize,
    depth: usize,
    path: &mut Vec<Move>,
    out: &mut Vec<String>,
    memo: &mut HashMap<(u64, usize), Option<usize>>,
) {
    let our_turn = b.side_to_move() == mating;
    if b.status() == GameStatus::Won {
        if !our_turn {
            out.push(
                path.iter()
                    .map(|m| m.to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
        return;
    }
    let mut mvs = Vec::new();
    b.generate_moves(|ms| {
        for m in ms {
            mvs.push(m);
        }
        false
    });
    for m in mvs {
        let mut c = b.clone();
        c.play_unchecked(m);
        let Some(v) = eval(&c, mating, depth - 1, memo) else {
            continue;
        };
        if our_turn && v != to_mate - 1 {
            continue;
        }
        path.push(m);
        lines(&c, mating, v, depth - 1, path, out, memo);
        path.pop();
    }
}

fn reference(fen: &str, max_ply: usize) -> Vec<String> {
    let b: Board = fen.parse().unwrap();
    let mating = b.side_to_move();
    let mut memo = HashMap::new();
    let Some(d) = eval(&b, mating, max_ply, &mut memo) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    lines(&b, mating, d, max_ply, &mut Vec::new(), &mut out, &mut memo);
    out.sort();
    out.dedup();
    out
}

fn app(fen: &str, max_ply: usize, memo_mb: Option<usize>) -> Vec<String> {
    let p = Position::new(fen.to_string(), max_ply);
    let p = match memo_mb {
        Some(mb) => p.with_memo_mb(mb),
        None => p,
    };
    let s = p.get_solutions().to_string();
    if s.is_empty() {
        return Vec::new();
    }
    let mut v: Vec<String> = s.lines().map(|l| l.to_string()).collect();
    v.sort();
    v
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> usize {
        (self.next() % n) as usize
    }
}

/// Scatter a few pieces at random. Produces mates densely, but never castling
/// rights or en passant squares.
fn scattered_position(rng: &mut Rng) -> Option<Board> {
    let mut bb = BoardBuilder::empty();
    bb.side_to_move = if rng.below(2) == 0 {
        Color::White
    } else {
        Color::Black
    };
    let mut used: Vec<usize> = Vec::new();
    fn place(
        bb: &mut BoardBuilder,
        used: &mut Vec<usize>,
        p: Piece,
        c: Color,
        rng: &mut Rng,
    ) -> bool {
        for _ in 0..40 {
            let s = rng.below(64);
            if p == Piece::Pawn && !(8..56).contains(&s) {
                continue;
            }
            if used.contains(&s) {
                continue;
            }
            used.push(s);
            bb.board[s] = Some((p, c));
            return true;
        }
        false
    }
    if !place(&mut bb, &mut used, Piece::King, Color::White, rng) {
        return None;
    }
    if !place(&mut bb, &mut used, Piece::King, Color::Black, rng) {
        return None;
    }
    let pieces = [
        Piece::Queen,
        Piece::Rook,
        Piece::Bishop,
        Piece::Knight,
        Piece::Pawn,
    ];
    let strong = if bb.side_to_move == Color::White {
        Color::White
    } else {
        Color::Black
    };
    for _ in 0..1 + rng.below(3) {
        let p = pieces[rng.below(5)];
        place(&mut bb, &mut used, p, strong, rng);
    }
    for _ in 0..rng.below(3) {
        let p = pieces[rng.below(5)];
        place(&mut bb, &mut used, p, !strong, rng);
    }
    bb.build().ok()
}

/// Play random legal moves from the start position, so castling rights, en
/// passant squares, promotions and real pawn structure all occur.
fn playout_position(rng: &mut Rng) -> Option<Board> {
    let mut b = Board::default();
    let n = 6 + rng.below(50);
    for _ in 0..n {
        if b.status() != GameStatus::Ongoing {
            return None;
        }
        let mut mvs = Vec::new();
        b.generate_moves(|ms| {
            for m in ms {
                mvs.push(m);
            }
            false
        });
        let m = mvs[rng.below(mvs.len() as u64)];
        b.play_unchecked(m);
    }
    (b.status() == GameStatus::Ongoing).then_some(b)
}

fn kings_adjacent(b: &Board) -> bool {
    let (wk, bk) = (b.king(Color::White), b.king(Color::Black));
    let fd = (wk.file() as i8 - bk.file() as i8).abs();
    let rd = (wk.rank() as i8 - bk.rank() as i8).abs();
    fd <= 1 && rd <= 1
}

#[test]
fn cross_check_scattered() {
    let mut rng = Rng(0x2024_1120_dead_beef);
    let (mut checked, mut mates, mut mismatches, mut bounded_mismatches) = (0, 0, 0, 0);
    while checked < 3000 {
        let Some(b) = scattered_position(&mut rng) else {
            continue;
        };
        if b.status() != GameStatus::Ongoing {
            continue;
        }
        // cozy-chess's validity check does not reject adjacent kings.
        if kings_adjacent(&b) {
            continue;
        }
        let fen = format!("{}", b);
        checked += 1;
        let ply = if checked % 7 == 0 { 5 } else { 3 };
        let r = reference(&fen, ply);
        let a = app(&fen, ply, None);
        if !r.is_empty() {
            mates += 1;
        }
        if r != a {
            mismatches += 1;
            if mismatches <= 5 {
                println!(
                    "MISMATCH {} ply={}\n  ref = {:?}\n  app = {:?}",
                    fen, ply, r, a
                );
            }
        }
        let bounded = app(&fen, ply, Some(0));
        if r != bounded {
            bounded_mismatches += 1;
            if bounded_mismatches <= 5 {
                println!(
                    "BOUNDED MISMATCH {} ply={}\n  ref     = {:?}\n  bounded = {:?}",
                    fen, ply, r, bounded
                );
            }
        }
    }
    println!(
        "SCATTERED={} with_mate={} mismatches={} bounded_mismatches={}",
        checked, mates, mismatches, bounded_mismatches
    );
    assert_eq!(mismatches, 0, "engine disagrees with reference solver");
    assert_eq!(
        bounded_mismatches, 0,
        "bounded memo disagrees with reference solver"
    );
}

#[test]
fn cross_check_playouts() {
    let mut rng = Rng(0x5151_9a7e_1234_abcd);
    let (mut checked, mut mates, mut castling, mut ep, mut mismatches, mut bounded_mismatches) = (0, 0, 0, 0, 0, 0);
    while checked < 400 {
        let Some(b) = playout_position(&mut rng) else {
            continue;
        };
        let fen = format!("{}", b);
        checked += 1;
        if fen.split(' ').nth(2) != Some("-") {
            castling += 1;
        }
        if fen.split(' ').nth(3) != Some("-") {
            ep += 1;
        }
        let r = reference(&fen, 3);
        let a = app(&fen, 3, None);
        if !r.is_empty() {
            mates += 1;
        }
        if r != a {
            mismatches += 1;
            if mismatches <= 5 {
                println!("PLAYOUT MISMATCH {}\n  ref = {:?}\n  app = {:?}", fen, r, a);
            }
        }
        let bounded = app(&fen, 3, Some(0));
        if r != bounded {
            bounded_mismatches += 1;
            if bounded_mismatches <= 5 {
                println!(
                    "PLAYOUT BOUNDED MISMATCH {}\n  ref     = {:?}\n  bounded = {:?}",
                    fen, r, bounded
                );
            }
        }
    }
    println!(
        "PLAYOUTS={} with_castling_rights={} with_ep={} with_mate={} mismatches={} bounded_mismatches={}",
        checked, castling, ep, mates, mismatches, bounded_mismatches
    );
    assert_eq!(mismatches, 0);
    assert_eq!(
        bounded_mismatches, 0,
        "bounded memo disagrees with reference solver"
    );
}

#[test]
fn mating_side_mated_is_not_a_solution() {
    // Black's Qxb7 checkmates White, the side trying to mate.
    let fen = "2k5/K7/8/8/5R2/2P2Q2/1q4r1/8 w - - 0 1";
    assert_eq!(app(fen, 3, None), reference(fen, 3));
    assert!(app(fen, 3, None).is_empty());

    // White is already checkmated / stalemated: no solutions.
    for fen in [
        "7k/8/8/8/8/8/6PP/r6K w - - 0 1",
        "7k/8/8/8/8/8/5q2/7K w - - 0 1",
    ] {
        let p = Position::new(fen.to_string(), 1);
        assert!(
            p.get_solutions().0.is_empty(),
            "spurious solution for {}",
            fen
        );
    }
}

/// Not a benchmark harness, just a like-for-like wall-clock comparison of the
/// engine against the naive reference. Run with:
///   cargo test --release --test cross_check -- --ignored --nocapture
#[test]
#[ignore]
fn speed_vs_reference() {
    const CASES: &[(&str, usize, &str)] = &[
        ("8/4k3/7R/R7/8/8/8/K7 w - - 0 1", 3, "m2 rook endgame"),
        (
            "rn1r2k1/1pq2p1p/p2p1bpB/3P4/P3Q3/2PB4/5PPP/2R1R1K1 w - - 0 1",
            3,
            "m2 middlegame",
        ),
        (
            "8/1N2N3/2r5/3qp2R/QP2kp1K/5R2/6B1/6B1 w - - 0 1",
            3,
            "m2 heavy",
        ),
        ("5k2/8/8/3Q2K1/8/8/8/8 w - - 0 1", 5, "m3 K+Q"),
        (
            "3r4/pR2N3/2pkb3/5p2/8/2B5/qP3PPP/4R1K1 w - - 0 1",
            5,
            "m3 middlegame",
        ),
        (
            "8/8/1B6/2N1p3/2k3K1/1R6/8/7B w - - 0 1",
            5,
            "m3 minor pieces",
        ),
        ("8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1", 7, "m4 K+Q"),
        ("8/3k4/8/3KR3/8/8/8/4B3 w - - 0 1", 7, "m4 K+R+B"),
        ("7k/8/5N1P/8/2p5/2N5/8/3K3R w - - 0 1", 7, "m4 middlegame"),
        (
            "8/4p3/1B6/2N5/2k5/1R4K1/8/7B w - - 0 1",
            7,
            "m4 minor pieces",
        ),
        ("2k5/8/4KR2/8/8/8/8/8 w - - 0 1", 9, "m5 K+R"),
    ];

    println!(
        "{:22} {:>4} {:>12} {:>12} {:>9}  lines",
        "case", "ply", "engine", "reference", "ratio"
    );
    for (fen, ply, name) in CASES {
        let t = std::time::Instant::now();
        let a = app(fen, *ply, None);
        let ta = t.elapsed();

        let t = std::time::Instant::now();
        let r = reference(fen, *ply);
        let tr = t.elapsed();

        assert_eq!(a, r, "disagreement on {}", name);
        let ratio = tr.as_secs_f64() / ta.as_secs_f64();
        println!(
            "{:22} {:>4} {:>12.2?} {:>12.2?} {:>8.2}x  {}",
            name,
            ply,
            ta,
            tr,
            ratio,
            a.len()
        );
    }
}
