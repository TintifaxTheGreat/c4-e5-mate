use cozy_chess::{Board, Color, GameStatus, Move};
use std::cell::Cell;

use super::dfpn_memo::{DfpnEntry, DfpnTable, INF};

pub struct DfpnResult {
    pub proved: bool,
    pub nodes: u64,
}

/// Runs df-pn to determine whether `attacker` has a forced mate from `board`.
/// `board.side_to_move()` must equal `attacker`.
pub(crate) fn dfpn_search(board: &Board, attacker: Color, table: &DfpnTable) -> DfpnResult {
    let nodes = Cell::new(0u64);
    let mut path: Vec<u64> = Vec::new();
    mid(board, attacker, INF, INF, table, &mut path, &nodes);
    let result = table.get(board.hash());
    DfpnResult {
        proved: result.map_or(false, |e| e.pn == 0),
        nodes: nodes.get(),
    }
}

fn mid(
    board: &Board,
    attacker: Color,
    pn_threshold: u32,
    dn_threshold: u32,
    table: &DfpnTable,
    path: &mut Vec<u64>,
    nodes: &Cell<u64>,
) {
    nodes.set(nodes.get() + 1);

    // GameStatus::Won means the side to move was checkmated (they lost).
    match board.status() {
        GameStatus::Won => {
            let entry = if board.side_to_move() != attacker {
                DfpnEntry { pn: 0, dn: INF } // defender checkmated — proved
            } else {
                DfpnEntry { pn: INF, dn: 0 } // attacker checkmated — impossible but guard
            };
            table.insert(board.hash(), entry);
            return;
        }
        GameStatus::Drawn => {
            table.insert(board.hash(), DfpnEntry { pn: INF, dn: 0 });
            return;
        }
        GameStatus::Ongoing => {}
    }

    let hash = board.hash();

    // Defender can claim a draw by repeating a position on the current path.
    if path.contains(&hash) {
        table.insert(hash, DfpnEntry { pn: INF, dn: 0 });
        return;
    }

    let mut moves: Vec<Move> = Vec::new();
    board.generate_moves(|mv_list| {
        for mv in mv_list {
            moves.push(mv);
        }
        false
    });

    if moves.is_empty() {
        table.insert(hash, DfpnEntry { pn: INF, dn: 0 });
        return;
    }

    let is_or = board.side_to_move() == attacker;

    let mut children: Vec<(Move, u32, u32)> = moves
        .into_iter()
        .map(|mv| {
            let mut child = board.clone();
            child.play_unchecked(mv);
            match table.get(child.hash()) {
                Some(e) => (mv, e.pn, e.dn),
                None => (mv, 1, 1),
            }
        })
        .collect();

    let (node_pn, node_dn) = compute_pn_dn(&children, is_or);

    if node_pn >= pn_threshold || node_dn >= dn_threshold {
        table.insert(hash, DfpnEntry { pn: node_pn, dn: node_dn });
        return;
    }

    path.push(hash);
    let mut last_selected: Option<usize> = None;

    loop {
        let (best_idx, second_best_key) = select_child(&children, is_or, last_selected);

        let (child_pn_th, child_dn_th) = if is_or {
            let pn_th = pn_threshold.min(second_best_key.saturating_add(1).min(INF));
            let dn_sum = saturating_sum(&children, |c| c.2);
            let dn_th = ((dn_threshold as u64 + children[best_idx].2 as u64)
                .saturating_sub(dn_sum as u64))
            .min(INF as u64) as u32;
            (pn_th, dn_th.max(1))
        } else {
            let dn_th = dn_threshold.min(second_best_key.saturating_add(1).min(INF));
            let pn_sum = saturating_sum(&children, |c| c.1);
            let pn_th = ((pn_threshold as u64 + children[best_idx].1 as u64)
                .saturating_sub(pn_sum as u64))
            .min(INF as u64) as u32;
            (pn_th.max(1), dn_th)
        };

        let mut child_board = board.clone();
        child_board.play_unchecked(children[best_idx].0);
        mid(
            &child_board,
            attacker,
            child_pn_th,
            child_dn_th,
            table,
            path,
            nodes,
        );

        match table.get(child_board.hash()) {
            Some(e) => {
                children[best_idx].1 = e.pn;
                children[best_idx].2 = e.dn;
            }
            None => {
                children[best_idx].1 = 1;
                children[best_idx].2 = 1;
            }
        }

        last_selected = Some(best_idx);

        let (new_pn, new_dn) = compute_pn_dn(&children, is_or);

        if new_pn >= pn_threshold || new_dn >= dn_threshold {
            path.pop();
            table.insert(hash, DfpnEntry { pn: new_pn, dn: new_dn });
            return;
        }
    }
}

fn saturating_sum(
    children: &[(Move, u32, u32)],
    get_field: impl Fn(&(Move, u32, u32)) -> u32,
) -> u32 {
    let sum: u64 = children.iter().map(|c| get_field(c) as u64).sum();
    sum.min(INF as u64) as u32
}

fn compute_pn_dn(children: &[(Move, u32, u32)], is_or: bool) -> (u32, u32) {
    if is_or {
        let pn = children.iter().map(|c| c.1).min().unwrap_or(INF);
        let dn = saturating_sum(children, |c| c.2);
        (pn, dn)
    } else {
        let pn = saturating_sum(children, |c| c.1);
        let dn = children.iter().map(|c| c.2).min().unwrap_or(INF);
        (pn, dn)
    }
}

/// Selects the best child to expand, applying the 1+ε trick to prevent
/// re-selecting the same child when two children have equal keys.
/// Returns (best_index, second_best_adjusted_key).
fn select_child(
    children: &[(Move, u32, u32)],
    is_or: bool,
    last_selected: Option<usize>,
) -> (usize, u32) {
    let adjusted_key = |i: usize| -> u32 {
        let base = if is_or { children[i].1 } else { children[i].2 };
        if last_selected == Some(i) {
            base.saturating_add(1).min(INF)
        } else {
            base
        }
    };

    let mut best_idx = 0;
    let mut best_key = adjusted_key(0);
    for i in 1..children.len() {
        let k = adjusted_key(i);
        if k < best_key {
            best_idx = i;
            best_key = k;
        }
    }

    let second_best_key = if children.len() == 1 {
        INF
    } else {
        let mut second = INF;
        for i in 0..children.len() {
            if i == best_idx {
                continue;
            }
            let k = adjusted_key(i);
            if k < second {
                second = k;
            }
        }
        second
    };

    (best_idx, second_best_key)
}
