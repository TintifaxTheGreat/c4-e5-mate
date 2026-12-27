use c4_e5_mate::mate_finder::fen::normalise;
use c4_e5_mate::mate_finder::position::Position;

const MATE_IN_3: &[(&str, usize)] = &[
    ("3r4/pR2N3/2pkb3/5p2/8/2B5/qP3PPP/4R1K1 w - -", 5),
    ("8/8/1B6/2N1p3/2k3K1/1R6/8/7B w - -", 5),
    ("5k2/8/8/3Q2K1/8/8/8/8 w - -", 5),
];

// (fen, max_plies)
const DENSE: &[(&str, usize)] = &[
    (
        "1q2B2q/2q1B1q1/3qkq2/qrr1rRRQ/3QKQ2/2Q3Q1/1Q2n2Q/Q3n3 w - -",
        19,
    ),
    ("5k2/p1p1pPpK/p3P1P1/6p1/8/p1p4P/P1P5/8 w - -", 23),
    ("7K/1p2p1p1/4P1Pk/1P4pP/2Bp2P1/p7/P2P4/8 w - -", 19),
];

const K_VS_K: &str = "4k3/8/8/8/8/8/8/4K3 w - -";
const KQ_VS_K_BTM: &str = "4k3/8/8/8/8/8/8/3QK3 b - -";

#[test]
fn dfpn_guided_matches_plain_id_mate_in_3() {
    for (fen_short, plies) in MATE_IN_3 {
        let fen = normalise(fen_short).expect("valid FEN");

        let p_plain = Position::new(fen.clone(), *plies);
        let plain_dist = p_plain.mate_distance().expect("plain ID should find mate");
        let plain_nodes = p_plain.stats().nodes;

        let p_guided = Position::new(fen.clone(), *plies);
        let (guided_dist, dfpn_nodes, id_nodes) = p_guided
            .mate_distance_with_dfpn()
            .expect("guided should find mate");

        println!(
            "{fen_short}: plain ID {plain_nodes} nodes | \
             DFPN {dfpn_nodes} nodes + guided ID {id_nodes} nodes"
        );

        assert_eq!(
            plain_dist, guided_dist,
            "distances must match for {fen_short}"
        );
    }
}

#[test]
fn dfpn_guided_non_mate_returns_none() {
    for fen_short in &[K_VS_K, KQ_VS_K_BTM] {
        let fen = normalise(fen_short).expect("valid FEN");
        let p = Position::new(fen, 1);
        assert!(
            p.mate_distance_with_dfpn().is_none(),
            "should return None for non-mate position: {fen_short}"
        );
    }
}

#[test]
#[ignore]
fn dfpn_guided_matches_plain_id_dense() {
    for (fen_short, plies) in DENSE {
        let fen = normalise(fen_short).expect("valid FEN");

        let p_plain = Position::new(fen.clone(), *plies).with_memo_mb(64);
        let plain_dist = p_plain.mate_distance().expect("plain ID should find mate");
        let plain_nodes = p_plain.stats().nodes;

        let p_guided = Position::new(fen.clone(), *plies).with_memo_mb(64);
        let (guided_dist, dfpn_nodes, id_nodes) = p_guided
            .mate_distance_with_dfpn()
            .expect("guided should find mate");

        println!(
            "{fen_short}: plain ID {plain_nodes} nodes | \
             DFPN {dfpn_nodes} nodes + guided ID {id_nodes} nodes"
        );

        assert_eq!(
            plain_dist, guided_dist,
            "distances must match for {fen_short}"
        );
    }
}
