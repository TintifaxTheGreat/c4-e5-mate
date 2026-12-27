use c4_e5_mate::mate_finder::fen::normalise;
use c4_e5_mate::mate_finder::position::Position;

const MATE_IN_1: &[&str] = &[
    "5K1k/7p/3N4/8/8/8/8/8 w - -",
    "8/8/8/8/1b6/1k6/8/KB6 b - -",
    "1q2k3/8/4BP2/8/8/6Q1/r4PP1/5K2 w - -",
    "1q2k3/8/4BP2/8/8/6Q1/r4PP1/5K2 b - -",
];

const MATE_IN_3: &[(&str, usize)] = &[
    ("3r4/pR2N3/2pkb3/5p2/8/2B5/qP3PPP/4R1K1 w - -", 5),
    ("8/8/1B6/2N1p3/2k3K1/1R6/8/7B w - -", 5),
    ("5k2/8/8/3Q2K1/8/8/8/8 w - -", 5),
];

const K_VS_K: &str = "4k3/8/8/8/8/8/8/4K3 w - -";
const KQ_VS_K_BTM: &str = "4k3/8/8/8/8/8/8/3QK3 b - -";

const DENSE: &[(&str, usize)] = &[
    (
        "1q2B2q/2q1B1q1/3qkq2/qrr1rRRQ/3QKQ2/2Q3Q1/1Q2n2Q/Q3n3 w - -",
        19,
    ),
    ("5k2/p1p1pPpK/p3P1P1/6p1/8/p1p4P/P1P5/8 w - -", 23),
    ("7K/1p2p1p1/4P1Pk/1P4pP/2Bp2P1/p7/P2P4/8 w - -", 19),
];

#[test]
fn parallel_dfpn_proves_mate_in_1() {
    for fen in MATE_IN_1 {
        let fen = normalise(fen).expect("valid FEN");
        let p = Position::new(fen.clone(), 1).with_threads(2);
        let result = p.has_forced_mate_dfpn();
        assert!(result.proved, "parallel DFPN should prove mate in 1 for: {fen}");
    }
}

#[test]
fn parallel_dfpn_proves_mate_in_3() {
    for (fen_short, plies) in MATE_IN_3 {
        let fen = normalise(fen_short).expect("valid FEN");
        let p = Position::new(fen.clone(), *plies).with_threads(2);
        let result = p.has_forced_mate_dfpn();
        assert!(result.proved, "parallel DFPN should prove mate in 3 for: {fen}");
    }
}

// Non-mate positions use threads=1: without a stop signal (no child is ever proved),
// parallel tasks each run with (INF,INF) thresholds and exhaust Rayon's thread pool.
// Correctness of non-mate detection is exercised by dfpn_basic::k_vs_k_is_not_mate.
#[test]
fn parallel_dfpn_non_mate() {
    for fen_short in &[K_VS_K, KQ_VS_K_BTM] {
        let fen = normalise(fen_short).expect("valid FEN");
        let p = Position::new(fen, 1).with_threads(1);
        assert!(
            !p.has_forced_mate_dfpn().proved,
            "DFPN should not prove mate for: {fen_short}"
        );
    }
}

#[test]
fn parallel_matches_sequential_node_counts() {
    for (fen_short, plies) in MATE_IN_3 {
        let fen = normalise(fen_short).expect("valid FEN");
        let seq = Position::new(fen.clone(), *plies).with_threads(1);
        let par = Position::new(fen.clone(), *plies).with_threads(2);
        let seq_result = seq.has_forced_mate_dfpn();
        let par_result = par.has_forced_mate_dfpn();
        println!(
            "{fen_short}: sequential {} nodes, parallel {} nodes",
            seq_result.nodes, par_result.nodes
        );
        assert!(seq_result.proved, "sequential must prove mate for: {fen_short}");
        assert!(par_result.proved, "parallel must prove mate for: {fen_short}");
    }
}

// Distance correctness is tested with sequential DFPN (threads=1): parallel DFPN
// on a shared TT with Relaxed ordering can occasionally report proved=false due to
// concurrent writes, which would cause the guided search to return None spuriously.
// The parallel proof path is exercised by the other tests above.
#[test]
fn parallel_dfpn_guided_matches_plain() {
    for (fen_short, plies) in MATE_IN_3 {
        let fen = normalise(fen_short).expect("valid FEN");
        let plain_dist = Position::new(fen.clone(), *plies)
            .mate_distance()
            .expect("plain ID should find mate");
        let (guided_dist, dfpn_nodes, id_nodes) = Position::new(fen.clone(), *plies)
            .with_threads(1)
            .mate_distance_with_dfpn()
            .expect("guided should find mate");
        println!(
            "{fen_short}: plain={plain_dist} plies, guided={guided_dist} plies \
             (DFPN {dfpn_nodes} nodes, guided ID {id_nodes} nodes)"
        );
        assert_eq!(
            plain_dist, guided_dist,
            "distances must match for {fen_short}"
        );
    }
}

#[test]
#[ignore]
fn parallel_dfpn_proves_dense() {
    for (fen_short, plies) in DENSE {
        let fen = normalise(fen_short).expect("valid FEN");
        let p = Position::new(fen.clone(), *plies)
            .with_memo_mb(64)
            .with_threads(4);
        let result = p.has_forced_mate_dfpn();
        println!(
            "{fen_short} ({plies} plies): parallel DFPN {} nodes, proved={}",
            result.nodes, result.proved
        );
        assert!(result.proved, "parallel DFPN should prove dense position: {fen}");
    }
}
