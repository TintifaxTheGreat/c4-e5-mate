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
cargo run --release -- --fen FEN|@FILE [--max-ply N] [--format best|lines|pgn|dot] [--out FILE] [--no-progress] [--stats] [--memo-mb N] [--forced] [--profile-root] [--max-time SECONDS] [--threads N]
cargo run --release -- --epd EPD|@FILE [--max-mate N] [--limit N] [--verbose] [--max-time SECONDS] [--memo-mb N] [--threads N]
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
inserts, peak entry count, the table budget in megabytes, and peak
resident memory in megabytes. It is only available in `--fen` mode.

`table_mb` is a **budget, not consumption**. The table is allocated with zeroed
pages that fault in lazily, so a shallow search reports a 256 MB budget beside a
peak of a few megabytes. Compare `table_mb` against `peak_rss_mb` to see how much of the
budget a position actually touched.

### `--memo-mb`: the transposition table

The table is a fixed-size, 8-way bucketed array — eight 8-byte slots per
64-byte cache line — allocated once and never grown; when a bucket is full the
entry searched at the shallowest horizon is evicted. **Memory is therefore bounded by the allocation regardless of position
complexity**, and the answer never depends on the table size — a smaller table
simply recomputes more.

The default is **256 MB**, reduced to 128 MB when the kernel reports
transparent huge pages unavailable, and additionally capped at 40% of available
memory with a floor of 16 MB. The figure does not depend on the hardware, which
is deliberate: an earlier rule used half the L3 cache size, which would pick
4 MB on an 8 MB-L3 laptop and 128 MB on a large server — a 32x spread driven by
a number that does not predict what the search needs.

**A larger table always does less work, and usually takes slightly longer.**
Wall time and peak RSS, quiet machine, five alternating repetitions:

| position | 16 MB | 256 MB (default) |
|---|---|---|
| sparse K+R, 15 plies | 0.08 s / 20 MB | 0.11 s / 260 MB |
| dense middlegame, 11 plies | 0.29 s / 20 MB | 0.39 s / 260 MB |
| tactical, 11 plies | 2.46 s / 20 MB | 2.86 s / 260 MB |
| dense middlegame, 13 plies | 8.61 s / 21 MB | 9.24 s / 261 MB |

So why default to the slower size? **Because the penalty for being too big is
bounded and the penalty for being too small is not.** Three positions from the
15-ply-plus dense suite:

| position | 16 MB | 256 MB |
|---|---|---|
| 15 plies, 18 pieces | 1.22 s / 8,094,969 nodes | 1.55 s / 8,029,378 nodes |
| 15 plies, 18 pieces | 9.55 s / 62,716,094 nodes | 10.15 s / 51,201,235 nodes |
| **19 plies, 17 pieces** | **69.9 s / 438,663,003 nodes** | **4.4 s / 19,836,207 nodes** |

The last row is the whole argument: at 16 MB that position thrashes, searching
twenty times the nodes and taking **16x longer**. The same position needs
27.8 s at 64 MB and 9.6 s at 128 MB, so 256 MB is simply the first size at
which it stops filling the table. Against that, the cost of the larger default
is a predictable 7–16% on positions that were never in trouble.

Practical advice, then: **if you are searching one dense position repeatedly and
have measured it, `--memo-mb 16` is likely 7–16% faster.** If you are searching
unknown positions, or anything deep, leave the default alone — the downside it
protects you from is far larger than the margin it costs.

Sizing is driven by capacity, not cache residency. Every position measured
filled its table completely: `peak_entries` lands exactly on capacity even at
256 MB, so there is no size at which the live set becomes cache-resident and
nothing to be gained by aiming for one.

Two details that otherwise look like bugs:

- The size **rounds down to a power-of-two bucket count**, so `--memo-mb 48`
  allocates exactly 32 MB.
- `--memo-mb 0` yields the minimum 16-slot table. That exists to force eviction
  on nearly every insert, and the cross-check sweep uses it to prove eviction
  cannot change an answer.

It is only available in `--fen` mode.

Alpha nodes — the mating side's — try likely checking moves first. Once any
mate is found the horizon narrows to `min_d - 1`, so finding a short mate early
makes every later sibling cheap: worth **−27% nodes and −28% time** at 13 plies.
The cost is two extra move-generation passes per node, which is **not** recovered
when no mate exists inside the horizon, because narrowing never engages — a
sparse no-mate search measured about **4% slower** (0.52 → 0.54 s). Accepted:
the loss is sub-second and the gain is seconds.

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

### `--threads`: parallel search

`--threads N` runs the search on N threads. **The default is 1**, deliberately:
a single-threaded search visits a deterministic number of nodes, and that node
count is the project's sharpest regression detector. Parallel runs do not
reproduce it. Every benchmark and every comparison in this repository is
measured at `--threads 1` for that reason.

Parallelism is also available over UCI as the standard `Threads` option.

**Correctness is unaffected.** Threads only change the order in which work is
done, never the result: the mate distance and the set of optimal root moves are
identical at every thread count. The transposition table is shared, which is
safe here in a way it would not be for a playing engine, because every entry is
a *fact* — a proven mate distance, or a proven absence of one within some
horizon — and a fact is true regardless of which thread established it.

What you can expect depends entirely on the position, and the spread is large:

| position | 1 thread | 8 threads | |
|---|---|---|---|
| 50 root moves, top move 42.6% of the work | 420.5 s | **113.6 s** | **3.70x** |
| 32 root moves, top move 96.4% of the work | 28.5 s | 27.9 s | 1.02x |
| 2,333-node search | 0.024 s | 0.024 s | unchanged |

**The dominant factor is how evenly the work is spread across root moves.** Run
`--profile-root` to see that distribution for your position: if one move holds
almost all the time, extra threads have nothing to do, and no amount of them
will help.

Two further notes for anyone extending this:

- **Splitting is confined to alpha nodes** — the mating side's. Defender nodes
  stop as soon as one reply survives, so splitting them speculates against the
  move ordering and was measured at **3.4x more nodes**. It is deliberately not
  done.
- **Parallel search here searches slightly *fewer* nodes, not more** — about 6%
  fewer on the position above. Threads share the best proven mate distance
  found so far, and a short mate discovered by a later root move tightens the
  horizon for siblings sooner than a sequential pass would have reached it.
  That is the opposite of the usual expectation for parallel search.

## Performance and memory

Measured on an AMD Ryzen 7 5700X (8 cores, 32 MiB L3) with 31 GB of RAM,
release build, one position at a time, `--no-progress --stats`, `--memo-mb 16`
(the figures below predate the 256 MB default; see `--memo-mb` above for the
effect of table size), wall times are medians of three runs.

Dense middlegame,
`7q/1p1N3p/1pk1P1pr/1N3p2/1pP5/3p3p/3P1B1K/1bb2B2 w - - 0 1`:

| plies | wall | peak RSS | nodes | live entries |
|---|---|---|---|---|
| 7 | 0.01 s | 20 MB | 18,382 | 13,191 |
| 9 | 0.05 s | 20 MB | 186,049 | 129,744 |
| 11 | 0.38 s | 21 MB | 1,808,284 | 910,857 |
| 13 | 8.94 s | 21 MB | 45,060,574 | 1,048,576 (table full) |

Sparse endgame, `4k3/8/8/8/8/8/8/3RK3 w - - 0 1` (K+R vs K):

| plies | wall | peak RSS | nodes | live entries |
|---|---|---|---|---|
| 11 | 0.02 s | 20 MB | 126,518 | 27,512 |
| 15 | 0.09 s | 21 MB | 834,932 | 101,761 |

Absolute wall times carry about **10% batch-to-batch uncertainty** even on an
idle machine — the same dense 13-ply case measured 8.93 s and 9.91 s minutes
apart. Within a single batch the spread is far tighter (9.52 / 9.51 / 9.49), so
figures measured together are comparable with each other; figures measured
hours apart are not. That is why the benchmark suite asserts node counts and
merely reports times, and why `scripts/ab.sh` interleaves two builds rather
than timing them in sequence.

**Peak memory is essentially flat.** It is set by the table budget, not by the
position, which is the point of a bounded table: at `--memo-mb 16` a 13-ply
dense search and a mate-in-1 both sit near 20 MB. The table saturates — at
16 MB, 1,048,576 entries is exactly its capacity — and the search absorbs that
by recomputing rather than by growing. Saturation is not peculiar to small
tables: every position measured filled its table at 256 MB too.

**Time is now the binding constraint, not memory.** Cost still grows steeply and
unevenly with depth, and the growth factor itself grows: on a deep forced-mate
run the last four depths cost 1.5x, 2.8x, 11.5x then 36x their predecessor, so
the final depth was 97% of the whole run. That is why no completion estimate is
offered.

Position type matters more than depth: the sparse endgame reaches 15 plies in
0.09 s, while the dense middlegame needs 8.94 s for 13.

Throughput runs at roughly **4 million nodes per second** on this machine, which
is a more stable predictor than any per-depth extrapolation.

The 111-entry mate-in-1-to-4 corpus slice solves in **1.39 s**,
all 111 found, 3,814,805 nodes at about 2.8M nodes/s.

## Limitations

- **Threefold repetition is not detected.** `cozy_chess::Board::status()` does not
  track it, so neither does this engine. Only reachable at `max_ply = 9` or deeper.
- **Castling is rendered in cozy-chess's king-takes-rook convention**, so long
  castling appears as `e1a1` rather than the standard UCI `e1c1`. Relevant when
  comparing output against external sources.
- Only mates for the side to move are found, so EPD `bm #-N` entries (where the
  side to move is mated) are unsupported.
- **Depth is limited by time, not memory.** The bounded table keeps peak memory
  near the configured budget at any depth, so the practical ceiling is however
  long you are willing to wait. Each additional ply on a dense position has
  measured anywhere from 3x to 36x the cost of the one before it, and the factor
  grows with depth, so the wall arrives abruptly.
- **`--max-ply` has no upper bound.** Recursion depth equals plies, so an absurd
  value will overflow the stack. Rust reports that as a clean
  `thread 'main' has overflowed its stack` abort rather than corrupting
  anything, but nothing stops you asking for it.
- **The search is single-threaded.** One core, roughly 4M nodes/s.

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

## Benchmarks

`tests/benchmark.rs` asserts node counts for a small set of canonical positions
and a corpus slice. The suite exists so that an unintended search change fails
a test instead of needing to be noticed.

### Running it

```bash
cargo test
```

runs the fast cases automatically, costing about 1.5 s. They assert node counts,
so an unintended search change fails the build.

```bash
cargo test --release --test benchmark -- --ignored --nocapture
```

runs the slow cases and the corpus. Takes roughly a minute. Use `--release`: the
dev profile is slower, mostly because `validate_check_gen` runs under
`debug_assertions` and re-generates moves at every final-ply node to verify the
superset argument.

### Node counts are asserted; wall times are only reported

This is the central design rule. Node counts are deterministic and
machine-independent. Wall times on one machine drifted about 10% within an hour,
which is larger than most effects worth chasing, so asserting them would make
the suite flaky and it would end up ignored or deleted.

### Three node-count figures exist, and all three are correct

- The single-position baselines and the corpus figure of 3,790,932 are measured
  through `mate_distance()`, the pure search.
- The `--epd` runner reports 3,814,805 for the same slice, because it uses
  `check_line` for entries carrying PV data.
- The CLI's default `best` format is higher again on positions where a mate is
  found, because it re-evaluates every root move afterwards to collect all
  optimal moves — 183,764 extra nodes at the dense 13-ply case.

Comparing any two of these is a mistake; each is only comparable with itself.

### How to update a baseline

When a change moves a node count intentionally: update the figure and the `note`
field in the same commit, and say in the note what changed it. The note exists
to stop a failing assertion being silently bumped — the number alone carries no
evidence that the move was intended or in the right direction.

### Node count is a tripwire, not a verdict

The checks-first ordering change raised the dense 11-ply node count by 6% while
making it about 10% faster, because it altered per-node cost. So a changed node
count means "look at this", not "revert this".

### Time budgets

Each case carries a budget 5–10x its measured time. The budget exists because
Rust's test harness has no per-test timeout, so a pathologically slow or
hanging search would otherwise block `cargo test` forever. Truncation is checked
before the node assertion, since a stopped search has a meaningless node count
and reporting a mismatch would misdiagnose it. A separate test asserts no fast
case exceeds half its budget, so budgets cannot silently drift too tight.

### Corpus

The 111-entry `#1`–`#4` corpus slice is asserted at 3,790,932 nodes with
111/111 solved. The corpus is never vendored; point `C4E5_CORPUS_EPD` at an EPD
file of `FEN bm #N;` lines to enable it. The test skips rather than fails when
the variable is unset or the file is absent.

## License

MIT. See [LICENSE](LICENSE).
