use cozy_chess::{Board, Color, GameStatus, Move};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

use super::dfpn_memo::{DfpnEntry, DfpnTable, INF};

pub struct DfpnResult {
    pub proved: bool,
    pub nodes: u64,
}

/// Runs df-pn to determine whether `attacker` has a forced mate from `board`.
/// `board.side_to_move()` must equal `attacker`.
pub(crate) fn dfpn_search(board: &Board, attacker: Color, table: &DfpnTable) -> DfpnResult {
    let running = AtomicBool::new(true);
    let nodes = Cell::new(0u64);
    let mut path: Vec<u64> = Vec::new();
    let (root_pn, _root_dn) = mid(board, attacker, INF, INF, table, &mut path, &nodes, &running);
    DfpnResult {
        proved: root_pn == 0,
        nodes: nodes.get(),
    }
}

/// Runs df-pn in parallel across root children. Each root child is searched
/// on its own OS thread; the first proved child signals the rest to stop.
pub(crate) fn dfpn_search_parallel(
    board: &Board,
    attacker: Color,
    table: &DfpnTable,
    threads: usize,
) -> DfpnResult {
    if threads <= 1 {
        return dfpn_search(board, attacker, table);
    }

    match board.status() {
        GameStatus::Won => {
            let entry = if board.side_to_move() != attacker {
                DfpnEntry { pn: 0, dn: INF }
            } else {
                DfpnEntry { pn: INF, dn: 0 }
            };
            table.insert(board.hash(), entry);
            return DfpnResult {
                proved: entry.pn == 0,
                nodes: 1,
            };
        }
        GameStatus::Drawn => {
            table.insert(board.hash(), DfpnEntry { pn: INF, dn: 0 });
            return DfpnResult {
                proved: false,
                nodes: 1,
            };
        }
        GameStatus::Ongoing => {}
    }

    let root_hash = board.hash();

    let mut moves: Vec<Move> = Vec::new();
    board.generate_moves(|mv_list| {
        for mv in mv_list {
            moves.push(mv);
        }
        false
    });

    if moves.is_empty() {
        table.insert(root_hash, DfpnEntry { pn: INF, dn: 0 });
        return DfpnResult {
            proved: false,
            nodes: 1,
        };
    }

    let running = AtomicBool::new(true);
    let n = moves.len();
    // One result slot per child; each thread writes to its own index — no aliasing.
    let result_slots: Vec<std::sync::Mutex<(u64, u32, u32)>> =
        (0..n).map(|_| std::sync::Mutex::new((0u64, 1u32, 1u32))).collect();

    // &AtomicBool is Copy+Send; each closure copies the thin pointer — no Arc needed.
    let running_ref: &AtomicBool = &running;

    // std::thread::scope guarantees every child gets its own OS thread and starts
    // immediately. Rayon work-stealing assigns tasks to per-thread deques: if the
    // proved child ends up behind infinite non-mate tasks in the same deque it
    // never runs, the stop signal is never set, and those tasks loop forever.
    //
    // Each thread also gets its own DfpnTable. The shared-TT design has a deeper
    // race: at every mid() call, children are initialised from TT. Another thread
    // can write pn=INF for a position on the winning path (from that thread's
    // path-based cycle detection). The winning thread reads pn=INF, the AND node's
    // sum overflows to INF, and it exits early as "disproved" — a false negative.
    // Per-thread tables eliminate all cross-thread TT contamination at the cost of
    // no inter-thread work sharing, which is acceptable for root-level parallelism.
    std::thread::scope(|s| {
        for (i, &mv) in moves.iter().enumerate() {
            let mut child = board.clone();
            child.play_unchecked(mv);
            let slot = &result_slots[i];
            // 1 MB per thread is ample for the subtrees each thread searches.
            let thread_table = DfpnTable::with_megabytes(1);
            s.spawn(move || {
                if !running_ref.load(Ordering::Relaxed) {
                    *slot.lock().unwrap() = (0, 1, 1);
                    return;
                }
                let nodes = Cell::new(0u64);
                let mut path = vec![root_hash];
                let (pn, dn) = mid(
                    &child,
                    attacker,
                    INF,
                    INF,
                    &thread_table,
                    &mut path,
                    &nodes,
                    running_ref,
                );
                let task_nodes = nodes.get();
                if pn == 0 {
                    running_ref.store(false, Ordering::Relaxed);
                }
                *slot.lock().unwrap() = (task_nodes, pn, dn);
            });
        }
    });

    let results: Vec<(u64, u32, u32)> = result_slots
        .into_iter()
        .map(|m| m.into_inner().unwrap())
        .collect();

    // Root is an OR node: pn = min(child.pn), dn = saturating_sum(child.dn).
    let root_pn = results.iter().map(|r| r.1).min().unwrap_or(INF);
    let root_dn = {
        let sum: u64 = results.iter().map(|r| r.2 as u64).sum();
        sum.min(INF as u64) as u32
    };
    table.insert(root_hash, DfpnEntry { pn: root_pn, dn: root_dn });

    let total_nodes: u64 = results.iter().map(|r| r.0).sum();
    DfpnResult {
        proved: root_pn == 0,
        nodes: total_nodes,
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
    running: &AtomicBool,
) -> (u32, u32) {
    if !running.load(Ordering::Relaxed) {
        return (1, 1);
    }
    nodes.set(nodes.get() + 1);

    // GameStatus::Won means the side to move was checkmated (they lost).
    match board.status() {
        GameStatus::Won => {
            let (pn, dn) = if board.side_to_move() != attacker {
                (0, INF) // defender checkmated — proved
            } else {
                (INF, 0) // attacker checkmated — impossible but guard
            };
            table.insert(board.hash(), DfpnEntry { pn, dn });
            return (pn, dn);
        }
        GameStatus::Drawn => {
            table.insert(board.hash(), DfpnEntry { pn: INF, dn: 0 });
            return (INF, 0);
        }
        GameStatus::Ongoing => {}
    }

    let hash = board.hash();

    // Defender can claim a draw by repeating a position on the current path.
    if path.contains(&hash) {
        table.insert(hash, DfpnEntry { pn: INF, dn: 0 });
        return (INF, 0);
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
        return (INF, 0);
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
        return (node_pn, node_dn);
    }

    path.push(hash);
    let mut last_selected: Option<usize> = None;

    loop {
        if !running.load(Ordering::Relaxed) {
            path.pop();
            return table.get(hash).map_or((1, 1), |e| (e.pn, e.dn));
        }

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
        // Use return value directly — avoids TT readback race under concurrent writes.
        let (child_pn, child_dn) = mid(
            &child_board,
            attacker,
            child_pn_th,
            child_dn_th,
            table,
            path,
            nodes,
            running,
        );
        children[best_idx].1 = child_pn;
        children[best_idx].2 = child_dn;

        last_selected = Some(best_idx);

        let (new_pn, new_dn) = compute_pn_dn(&children, is_or);

        if new_pn >= pn_threshold || new_dn >= dn_threshold {
            path.pop();
            table.insert(hash, DfpnEntry { pn: new_pn, dn: new_dn });
            return (new_pn, new_dn);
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
