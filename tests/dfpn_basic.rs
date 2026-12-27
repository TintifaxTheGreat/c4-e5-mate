use c4_e5_mate::mate_finder::fen::normalise;
use c4_e5_mate::mate_finder::position::Position;

const MATE_IN_1: &[&str] = &[
    "5K1k/7p/3N4/8/8/8/8/8 w - -",
    "8/8/8/8/1b6/1k6/8/KB6 b - -",
    "1q2k3/8/4BP2/8/8/6Q1/r4PP1/5K2 w - -",
    "1q2k3/8/4BP2/8/8/6Q1/r4PP1/5K2 b - -",
];

const MATE_IN_3: &[&str] = &[
    "3r4/pR2N3/2pkb3/5p2/8/2B5/qP3PPP/4R1K1 w - -",
    "8/8/1B6/2N1p3/2k3K1/1R6/8/7B w - -",
    "5k2/8/8/3Q2K1/8/8/8/8 w - -",
];

// K vs K — drawn by insufficient material, no forced mate for either side.
const K_VS_K: &str = "4k3/8/8/8/8/8/8/4K3 w - -";

// KQ vs K, black to move — black has no forced mate.
const KQ_VS_K_BTM: &str = "4k3/8/8/8/8/8/8/3QK3 b - -";

const DENSE: &[(&str, usize)] = &[
    (
        "1q2B2q/2q1B1q1/3qkq2/qrr1rRRQ/3QKQ2/2Q3Q1/1Q2n2Q/Q3n3 w - -",
        10,
    ),
    ("5k2/p1p1pPpK/p3P1P1/6p1/8/p1p4P/P1P5/8 w - -", 12),
    ("7K/1p2p1p1/4P1Pk/1P4pP/2Bp2P1/p7/P2P4/8 w - -", 10),
];

#[test]
fn mate_in_1_dfpn_proves_all() {
    for fen in MATE_IN_1 {
        let fen = normalise(fen).expect("valid FEN");
        let p = Position::new(fen.clone(), 1);
        let dfpn = p.has_forced_mate_dfpn();
        let id = p.mate_distance();
        println!(
            "mate-in-1 {}: DFPN {} nodes, ID {} nodes",
            fen,
            dfpn.nodes,
            p.stats().nodes
        );
        assert!(dfpn.proved, "DFPN should prove mate in 1 for: {fen}");
        assert_eq!(id, Some(1), "ID should also find mate in 1 for: {fen}");
    }
}

#[test]
fn mate_in_3_dfpn_proves_all() {
    for fen in MATE_IN_3 {
        let fen = normalise(fen).expect("valid FEN");
        let p = Position::new(fen.clone(), 5);
        let dfpn = p.has_forced_mate_dfpn();
        let id = p.mate_distance();
        println!(
            "mate-in-3 {}: DFPN {} nodes, ID {} nodes",
            fen,
            dfpn.nodes,
            p.stats().nodes
        );
        assert!(dfpn.proved, "DFPN should prove mate in 3 for: {fen}");
        assert!(
            id.is_some(),
            "ID should also find mate in 3 for: {fen}"
        );
    }
}

#[test]
fn k_vs_k_is_not_mate() {
    let fen = normalise(K_VS_K).expect("valid FEN");
    let p = Position::new(fen, 1);
    let result = p.has_forced_mate_dfpn();
    assert!(!result.proved, "K vs K has no forced mate");
}

#[test]
fn kq_vs_k_btm_is_not_mate() {
    let fen = normalise(KQ_VS_K_BTM).expect("valid FEN");
    let p = Position::new(fen, 1);
    let result = p.has_forced_mate_dfpn();
    assert!(!result.proved, "KQ vs K with black to move: black has no forced mate");
}

#[test]
#[ignore]
fn dense_deep_dfpn_proves_all() {
    for (fen_short, mate_moves) in DENSE {
        let fen = normalise(fen_short).expect("valid FEN");
        let plies = 2 * mate_moves - 1;
        let p = Position::new(fen.clone(), plies).with_memo_mb(64);
        let result = p.has_forced_mate_dfpn();
        println!(
            "dense {fen_short} (m{mate_moves}): DFPN {} nodes, proved={}",
            result.nodes, result.proved
        );
        assert!(
            result.proved,
            "DFPN should prove dense mate-in-{mate_moves} for: {fen}"
        );
    }
}
