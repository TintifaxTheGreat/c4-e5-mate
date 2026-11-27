# c4-e5-mate

A chess mate finder built on [`cozy-chess`](https://crates.io/crates/cozy-chess).
Given a position as a FEN string and a maximum depth in plies, it finds **every**
forced-mate line available to the side to move within that horizon. It ships as a
library plus one binary, `c4-e5-mate`: with arguments it runs as a CLI, and
without arguments it enters the UCI loop.

## Build

```bash
cargo build --release
```

## Library usage

```rust
use c4_e5_mate::mate_finder::position::Position;

fn main() {
    let fen = "5K1k/7p/3N4/8/8/8/8/8 w - - 0 1";
    let position = Position::new(fen.to_string(), 1);
    let lines = position.get_solutions();
    println!("{}", lines);
}
```

`Position::new` takes the FEN and the maximum search depth in plies. `max_ply`
must be **odd** (the search ends on the mating side's move), and `new` panics if
the FEN does not parse. `get_solutions()` returns a `ChessLines`; an empty one
means no forced mate was found within the horizon. For the position above the
example prints `d6f7`.

The engine only finds mates **for the side to move**. It cannot show that the
side to move is being mated.

Three semantics are worth knowing because they surprise people:

1. **Lines vary in length.** The mating side always plays a fastest mate, but
   the defender may play anything legal, so a defence that walks into a *quicker*
   mate produces a *shorter* line.
2. Consequently the forced-mate distance is the length of the **longest** line,
   never the shortest.
3. `ChessLines`' `Display` sorts the lines, so output is deterministic.

## Binaries

- **`c4-e5-mate`** (`src/main.rs`) is the single entry point. With arguments it
  runs as a CLI; without arguments it enters the UCI loop.

```bash
cargo run --release -- --fen FEN|@FILE [--max-ply N] [--format best|lines|pgn|dot] [--out FILE] [--no-progress] [--stats] [--min-cache-horizon N] [--memo-mb N] [--forced]
cargo run --release -- --epd EPD|@FILE [--max-mate N] [--limit N] [--verbose]
```

A bare argument is a value; a value prefixed with `@` is read from a file.

### Output formats

`--format` defaults to **`best`**, which reports the mate distance once followed
by every root move that achieves it:

```console
$ cargo run --release -- --fen "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1" --max-ply 7
mate in 4
Qd5
Kf5
```

Moves are in standard algebraic notation. The distance is printed once because
it is a property of the position, not of any one move: every move listed mates
in the same minimum number of moves. A position with no forced mate inside the
horizon reports `no forced mate within N plies`.

The remaining formats are `lines` (every forced-mate line, one per line), `pgn`
(a move tree using PGN recursive annotation variations) and `dot` (the solution
DAG as Graphviz input).

**All formats write to standard output** unless `--out FILE` redirects them;
`--out -` names standard output explicitly. Progress and summary reporting moves
to standard error whenever standard output is carrying the solution, so piping
stays clean.

### `--forced`: all-checks mates

`--forced` restricts the mating side to **checking moves only**; the defender
still plays anything legal. The result is the shortest mate in which every
mating-side move gives check.

This is a different question, not a faster search, and the answer can be
different in kind. If the fastest mate needs a quiet move, there is no
all-checks mate at all:

```console
$ cargo run --release -- --fen "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1" --max-ply 7
mate in 4
Qd5
Kf5

$ cargo run --release -- --fen "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1" --max-ply 7 --forced
no forced mate within 7 plies
```

`Kf5` is a quiet king move, so it cannot appear in an all-checks line, and here
every mate needs one. When an all-checks mate does exist it is at least as long
as the ordinary forced mate, since restricting your own options can never
shorten one.

### Progress reporting

When stderr is a terminal, a progress bar is drawn in place while the search
runs:

```
Finding mate positions  ━━━━━━━━━━━━━━━━━─────────────  depth 31/31  elapsed 16.5 s  68.5M nodes  4.2M/s
```

Every field is a measurement. The bar **never shows a percentage or an estimated
time remaining**, and that is deliberate rather than an omission. Cost per depth
grows by a factor that itself grows — on one measured position the last four
depths cost 1.5x, 2.8x, 11.5x then 36x the one before — so the final depth was
**97% of the entire runtime**. No extrapolation from completed depths can
anticipate that, and a bar pinned at 99% for most of a run is worse than no
number at all.

What the fill does show is progress through the move lists at the root and one
ply below it, with each depth weighted by the observed growth so the final depth
owns most of the width. It advances left to right exactly once and never
reverses. On positions whose proof is concentrated in a single line it will
park — the node counter is then the signal that work is ongoing. That is an
honest picture: if one subtree is nearly the whole problem, a smoothly advancing
bar would be lying about where the work is.

When stderr is not a terminal, no bar is drawn and output stays clean.
`--no-progress` suppresses the bar even on a terminal.

`--stats` prints a single line to stderr after the search completes, reporting
nodes evaluated, cache probes, hits on `exact`, hits on `failed_depth`, misses,
inserts, insert-skips, peak entry count, the table budget in megabytes, and peak
resident memory in megabytes. It is only available in `--fen` mode.

`table_mb` is a **budget, not consumption**. The table is allocated with zeroed
pages that fault in lazily, so a shallow search reports a 16 MB budget beside a
6 MB peak. Compare `table_mb` against `peak_rss_mb` to see how much of the
budget a position actually touched.

### `--memo-mb`: the transposition table

The table is a fixed-size, 4-way bucketed array, allocated once and never
grown; when a bucket is full the entry searched at the shallowest horizon is
evicted. **Memory is therefore bounded by the allocation regardless of position
complexity**, and the answer never depends on the table size — a smaller table
simply recomputes more.

The default is **half the L3 cache size** (read from sysfs), clamped to 4–256 MB
and additionally capped at 40% of available memory. On a machine with 32 MiB of
L3 that is 16 MB. The target is cache residency rather than capacity: this
search is memory-latency-bound, so a table that fits in L3 makes every probe an
L3 hit, and a bigger table costs **both** memory and time.

That is worth stating plainly because it inverts the usual expectation. A
larger table always does less *work* and more often takes *longer*:

| position | 4 MB | **16 MB (default)** | 64 MB | 256 MB |
|---|---|---|---|---|
| sparse K+R, 15 plies | 0.08 s / 8 MB | **0.09 s / 20 MB** | 0.14 s / 68 MB | 0.27 s / 206 MB |
| dense middlegame, 11 plies | 0.38 s / 8 MB | **0.42 s / 20 MB** | 0.44 s / 68 MB | 0.60 s / 260 MB |
| dense middlegame, 13 plies | 13.01 s / 9 MB | **12.76 s / 21 MB** | 13.67 s / 69 MB | 13.73 s / 261 MB |

Medians of three runs. At 13 plies the 256 MB table searches 51.4M nodes against
the 16 MB table's 61.9M — 17% less work for 8% more time and twelve times the
memory. **Leave the default alone unless you have measured a gain on your own
position.**

Two details that otherwise look like bugs:

- The size **rounds down to a power-of-two bucket count**, so `--memo-mb 48`
  allocates exactly 32 MB.
- `--memo-mb 0` yields the minimum 16-slot table. That exists to force eviction
  on nearly every insert, and the cross-check sweep uses it to prove eviction
  cannot change an answer.

It is only available in `--fen` mode.

`--min-cache-horizon N` is a **legacy tuning knob**, kept for experimentation.
It skips memoising any node whose remaining search horizon is below `N` plies,
trading recomputation for memory. It was useful when the table was unbounded and
a dense 13-ply search peaked above 3 GB; with a bounded table defaulting to
16 MB there is little left for it to save. The default of `1` inserts every
non-terminal node. Skipping an insert never changes the answer, only the time
taken, so any value is correct. It is only available in `--fen` mode.

The final mating ply generates only moves that can give check, because checkmate
requires the king to be in check and a non-checking move can therefore never be
the mating move. The generated set is a superset of the genuine checking moves,
so the answer is unchanged — it is faster, not different. This is unconditional
and has no flag.

Defender nodes try capturing moves before the rest, for the same reason in
reverse: a defender node is abandoned as soon as one reply escapes mate, and
capturing the mating piece is the most common escape, so finding it early skips
whole subtrees. Also unconditional.

> **Warning:** a single deep position can allocate gigabytes. Use `--max-mate`
> and `--limit` to bound how deep and how many positions are attempted.

## Performance and memory

Measured on a 31 GB machine, release build, one position at a time,
`--no-progress --stats`.

Dense middlegame,
`7q/1p1N3p/1pk1P1pr/1N3p2/1pP5/3p3p/3P1B1K/1bb2B2 w - - 0 1`:

| plies | wall | peak RSS | nodes | distinct positions memoised |
|---|---|---|---|---|
| 7 | 0.01 s | 5.8 MB | 24,551 | 17,118 |
| 9 | 0.13 s | 17.3 MB | 378,814 | 257,508 |
| 11 | 1.44 s | 108.7 MB | 4,199,876 | 2,826,075 |
| 13 | 72.68 s | 3,346.7 MB | 160,511,894 | 112,490,092 |

Cost grows steeply and unevenly with depth: on this position the per-move factor
measured **13x, 13x, then 44x**, and peak memory grew **3.4x, 6.4x, then 31x**.
**Memory is the binding constraint, not time.** Extrapolating one more ply puts
15 plies near 100 GB, which is unreachable on a 31 GB machine, so roughly 13
plies is the current practical ceiling for dense positions — and it is a memory
ceiling.

Position type matters more than depth. A sparse endgame,
`4k3/8/8/8/8/8/8/3RK3 w - - 0 1` (K+R vs K), reaches 11 plies in 0.02 s and
6.0 MB, and 15 plies in 0.09 s and 7.4 MB. The dense middlegame above cannot
reach 15 plies at all.

`--min-cache-horizon` is the available lever. On the dense 13-ply case, `3` cuts
peak memory **7.9x** (3.35 GB → 422 MB) for **+44%** wall time, and `5` cuts it
**110x** (→ 30.5 MB) for **3.2x** wall time. It never changes the answer. The
default of `1` is unchanged because sparse endgames regress badly under it:
`4k3/8/8/8/8/8/8/3RK3` at 15 plies is **3.3x** slower at `3` for a **1.9%**
memory saving.

The 111-entry mate-in-1-to-4 slice of `matetrackpv.epd` solves in **3.56 s**.

## Limitations

- **Threefold repetition is not detected.** `cozy_chess::Board::status()` does not
  track it, so neither does this engine. Only reachable at `max_ply = 9` or deeper.
- **Castling is rendered in cozy-chess's king-takes-rook convention**, so long
  castling appears as `e1a1` rather than the standard UCI `e1c1`. Relevant when
  comparing output against external sources.
- Only mates for the side to move are found, so EPD `bm #-N` entries (where the
  side to move is mated) are unsupported.
- **Dense positions beyond about 13 plies are out of reach for memory reasons.**
  A dense middlegame at 13 plies already peaks near 3.35 GB, and the next ply
  extrapolates to roughly 100 GB, beyond a 31 GB machine. Sparse endgames scale
  much further.

## Testing

```bash
cargo test
```

The suite runs in about 12 s. The `tests/mate_in_1.rs` through
`tests/mate_in_5.rs` binaries assert exact expected mate lines, and
`tests/cross_check.rs` cross-checks the engine against an independent reference
solver on randomly generated positions. `speed_vs_reference` is `#[ignore]`d and
compares wall-clock times against that reference:

```bash
cargo test --release --test cross_check -- --ignored --nocapture
```

The dev profile deliberately sets `opt-level = 1`. At the default `opt-level = 0`
the suite takes about 269 s instead of about 12 s, because the compute-bound
search needs the optimizer to inline `cozy-chess`'s bitboard code. This is
intentional; do not remove it.

## License

MIT. See [LICENSE](LICENSE).
