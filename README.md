# c4-e5-mate

A chess mate finder with a UCI interface, built on [`cozy-chess`](https://crates.io/crates/cozy-chess).
Given a position as a FEN string and a maximum depth in plies, it finds every
forced-mate line available to the side to move within that horizon, or proves
that no mate exists within it. Optionally outputs Graphviz dot-format or PGN.

## Install

```bash
git clone https://github.com/TintifaxTheGreat/c4-e5-mate
cd c4-e5-mate
RUSTFLAGS="-C target-cpu=native" cargo install --path .
```

## Example

Rotlewi–Rubinstein, Łódź 1907, after 22...Rxc3 23.gxh4, black to move.

<img src="https://raw.githubusercontent.com/TintifaxTheGreat/c4-e5-mate/refs/heads/master/docs/rubinstein-1907.png"
     alt="Rotlewi–Rubinstein, Łódź 1907, after 23.gxh4; Black to move and mate in 8 with Rd2"
     width="360">

```console
$ c4-e5-mate --fen "3r2k1/1b3ppp/pb2p3/1p2P3/1P2BPnP/P1r5/1B2Q2P/R4R1K b - - 0 23" \
    --max-ply 15 --threads 8 --memo-mb 1024
mate in 8
Rd2
```

Sam Loyd, Scientific American 1877

<img src="https://raw.githubusercontent.com/TintifaxTheGreat/c4-e5-mate/refs/heads/master/docs/loyd-1877.png"
     alt="Sam Loyd, Scientific American 1877"
     width="360">

```console
c4-e5-mate --fen "8/8/8/3NBp2/4k3/4N3/4Q3/3Knr2 w - - 0 1" --max-ply 7 --format pgn
```
<details>
  <summary>PGN output</summary>

```text
[Event "?"]
[Site "?"]
[Date "????.??.??"]
[Round "?"]
[White "?"]
[Black "?"]
[Result "*"]
[FEN "8/8/8/3NBp2/4k3/4N3/4Q3/3Knr2 w - - 0 1"]
[SetUp "1"]

1. Qxf1 (1. Nxf5+ 1... Kxd5 (1... Kxf5 2. Qh5+ 2... Ke4 (2... Ke6 3. Nc7+ 3... Kd7 (3... Ke7 4. Qe8#) 4. Qe8#) 3. Nc3+ 3... Kd3 (3... Ke3 4. Qe2#) 4. Qe2#) 2. Qb5+ 2... Ke4 (2... Ke6 3. Ng7+ 3... Ke7 (3... Kf7 4. Qe8#) 4. Qe8#) 3. Nd6+ (3. Ng3+ 3... Ke3 (3... Kf3 4. Qe2#) 4. Qe2#) 3... Ke3 (3... Kf3 4. Qe2#) 4. Qe2#) 1... Nc2 (1... Nd3 2. Qxf5#) (1... Nf3 2. Ba1 (2. Bb2 2... Nd2 (2... Nd4 3. Qf4+ 3... Kd3 4. Nb4# (4. Qxd4#)) (2... Ne1 3. Qxf5#) (2... Ne5 3. Qxf5#) (2... Ng1 3. Qxf5#) (2... Ng5 3. Qxf5#) (2... Nh2 3. Qxf5#) (2... Nh4 3. Kc2 (3. Ke2 3... f4 (3... Nf3 4. Qb1# (4. Qxf3#)) (3... Ng2 4. Nf6# (4. Qb1#) (4. Qf3#) (4. Qxf5#) (4. Qxg2#)) (3... Ng6 4. Nf6# (4. Qb1#) (4. Qf3#) (4. Qxf5#) (4. Qg2#) (4. Qh1#)) 4. Nf6# (4. Qb1#) (4. Qxf4#)) (3. Qc4+ 3... Kf3 4. Qf4#) (3. Qf4+ 3... Kd3 4. Nb4# (4. Qc4#) (4. Qd4#)) 3... f4 (3... Nf3 4. Qd3#) (3... Ng2 4. Qxf5# (4. Qxg2#)) (3... Ng6 4. Qxf5# (4. Qg2#) (4. Qh1#)) 4. Qxf4#) (2... f4 3. Nf6+ 3... Kxe3 4. Qe2#) 3. Qxf5#) (2. Bc3 2... Nd2 (2... Nd4 3. Qf4+ 3... Kd3 4. Qxd4#) (2... Ne1 3. Qxf5#) (2... Ne5 3. Qxf5#) (2... Ng1 3. Qxf5#) (2... Ng5 3. Qxf5#) (2... Nh2 3. Qxf5#) (2... Nh4 3. Kc2 (3. Ke2 3... f4 (3... Nf3 4. Qb1# (4. Qxf3#)) (3... Ng2 4. Nf6# (4. Qb1#) (4. Qf3#) (4. Qxf5#) (4. Qxg2#)) (3... Ng6 4. Nf6# (4. Qb1#) (4. Qf3#) (4. Qxf5#) (4. Qg2#) (4. Qh1#)) 4. Nf6# (4. Qb1#) (4. Qxf4#)) (3. Qc4+ 3... Kf3 4. Qf4#) (3. Qf4+ 3... Kd3 4. Qc4# (4. Qd4#)) 3... f4 (3... Nf3 4. Qd3#) (3... Ng2 4. Qxf5# (4. Qxg2#)) (3... Ng6 4. Qxf5# (4. Qg2#) (4. Qh1#)) 4. Qxf4#) (2... f4 3. Nf6+ 3... Kxe3 4. Qe2#) 3. Qxf5#) (2. Bf6 2... Nd2 (2... Nd4 3. Qf4+ 3... Kd3 4. Qxd4#) (2... Ne1 3. Qxf5#) (2... Ne5 3. Kc2 3... Kd4 (3... Nc4 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Nc6 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Nd3 4. Qxf5# (4. Qg2#) (4. Qh1#)) (3... Nd7 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Nf3 4. Qd3#) (3... Nf7 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Ng4 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Ng6 4. Qxf5# (4. Qg2#) (4. Qh1#)) (3... f4 4. Qxf4#) 4. Qc4#) (2... Ng1 3. Qxf5#) (2... Ng5 3. Qxf5#) (2... Nh2 3. Qxf5#) (2... Nh4 3. Kc2 (3. Ke2 3... f4 (3... Nf3 4. Qb1# (4. Qxf3#)) (3... Ng2 4. Nc3# (4. Qb1#) (4. Qf3#) (4. Qxf5#) (4. Qxg2#)) (3... Ng6 4. Nc3# (4. Qb1#) (4. Qf3#) (4. Qxf5#) (4. Qg2#) (4. Qh1#)) 4. Nc3# (4. Qb1#) (4. Qxf4#)) (3. Qc4+ 3... Kf3 4. Qf4#) (3. Qf4+ 3... Kd3 4. Nb4# (4. Qc4#) (4. Qd4#)) 3... f4 (3... Nf3 4. Qd3#) (3... Ng2 4. Qxf5# (4. Qxg2#)) (3... Ng6 4. Qxf5# (4. Qg2#) (4. Qh1#)) 4. Qxf4#) (2... f4 3. Nc3+ 3... Kxe3 4. Qe2#) 3. Qxf5#) (2. Bg7 2... Nd2 (2... Nd4 3. Qf4+ 3... Kd3 4. Qxd4#) (2... Ne1 3. Qxf5#) (2... Ne5 3. Kc2 3... Kd4 (3... Nc4 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Nc6 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Nd3 4. Qxf5# (4. Qg2#) (4. Qh1#)) (3... Nd7 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Nf3 4. Qd3#) (3... Nf7 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Ng4 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Ng6 4. Qxf5# (4. Qg2#) (4. Qh1#)) (3... f4 4. Qxf4#) 4. Qc4#) (2... Ng1 3. Qxf5#) (2... Ng5 3. Qxf5#) (2... Nh2 3. Qxf5#) (2... Nh4 3. Kc2 (3. Ke2 3... f4 (3... Nf3 4. Qb1# (4. Qxf3#)) (3... Ng2 4. Nc3# (4. Qb1#) (4. Qf3#) (4. Qxf5#) (4. Qxg2#)) (3... Ng6 4. Nc3# (4. Qb1#) (4. Qf3#) (4. Qxf5#) (4. Qg2#) (4. Qh1#)) 4. Nc3# (4. Qb1#) (4. Qxf4#)) (3. Qc4+ 3... Kf3 4. Qf4#) (3. Qf4+ 3... Kd3 4. Nb4# (4. Qc4#) (4. Qd4#)) 3... f4 (3... Nf3 4. Qd3#) (3... Ng2 4. Qxf5# (4. Qxg2#)) (3... Ng6 4. Qxf5# (4. Qg2#) (4. Qh1#)) 4. Qxf4#) (2... f4 3. Nc3+ 3... Kxe3 4. Qe2#) 3. Qxf5#) (2. Bh8 2... Nd2 (2... Nd4 3. Qf4+ 3... Kd3 4. Qxd4#) (2... Ne1 3. Qxf5#) (2... Ne5 3. Kc2 3... Kd4 (3... Nc4 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Nc6 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Nd3 4. Qxf5# (4. Qg2#) (4. Qh1#)) (3... Nd7 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Nf3 4. Qd3#) (3... Nf7 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Ng4 4. Qf4# (4. Qxf5#) (4. Qg2#) (4. Qh1#)) (3... Ng6 4. Qxf5# (4. Qg2#) (4. Qh1#)) (3... f4 4. Qxf4#) 4. Qc4#) (2... Ng1 3. Qxf5#) (2... Ng5 3. Qxf5#) (2... Nh2 3. Qxf5#) (2... Nh4 3. Kc2 (3. Ke2 3... f4 (3... Nf3 4. Qb1# (4. Qxf3#)) (3... Ng2 4. Nc3# (4. Qb1#) (4. Qf3#) (4. Qxf5#) (4. Qxg2#)) (3... Ng6 4. Nc3# (4. Qb1#) (4. Qf3#) (4. Qxf5#) (4. Qg2#) (4. Qh1#)) 4. Nc3# (4. Qb1#) (4. Qxf4#)) (3. Qc4+ 3... Kf3 4. Qf4#) (3. Qf4+ 3... Kd3 4. Nb4# (4. Qc4#) (4. Qd4#)) 3... f4 (3... Nf3 4. Qd3#) (3... Ng2 4. Qxf5# (4. Qxg2#)) (3... Ng6 4. Qxf5# (4. Qg2#) (4. Qh1#)) 4. Qxf4#) (2... f4 3. Nc3+ 3... Kxe3 4. Qe2#) 3. Qxf5#) 2... Nd2 (2... Nd4 3. Qf4+ 3... Kd3 4. Nb4# (4. Qxd4#)) (2... Ne1 3. Qxf5#) (2... Ne5 3. Qxf5#) (2... Ng1 3. Qxf5#) (2... Ng5 3. Qxf5#) (2... Nh2 3. Qxf5#) (2... Nh4 3. Kc2 (3. Ke2 3... f4 (3... Nf3 4. Qb1# (4. Qxf3#)) (3... Ng2 4. Nf6# (4. Qb1#) (4. Qf3#) (4. Qxf5#) (4. Qxg2#)) (3... Ng6 4. Nf6# (4. Qb1#) (4. Qf3#) (4. Qxf5#) (4. Qg2#) (4. Qh1#)) 4. Nf6# (4. Qb1#) (4. Qxf4#)) (3. Qc4+ 3... Kf3 4. Qf4#) (3. Qf4+ 3... Kd3 4. Nb4# (4. Qc4#) (4. Qd4#)) 3... f4 (3... Nf3 4. Qd3#) (3... Ng2 4. Qxf5# (4. Qxg2#)) (3... Ng6 4. Qxf5# (4. Qg2#) (4. Qh1#)) 4. Qxf4#) (2... f4 3. Nf6+ 3... Kxe3 4. Qe2#) 3. Qxf5#) (1... Ng2 2. Qxf5#) (1... Kxe5 2. Qf4+ 2... Ke6 3. Qc7 3... Nc2 (3... Nd3 4. Qe7#) (3... Nf3 4. Qe7#) (3... Ng2 4. Qe7#) (3... f4 4. Qe7#) 4. Qe7#) (1... f4 2. Qxf4+ 2... Kd3 3. Nb4# (3. Qc4#) (3. Qd4#) (3. Qf5#)) 2. Qxf5# *
```

</details>

## Library usage

### Documentation
https://docs.rs/c4-e5-mate/latest/c4_e5_mate/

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
must be odd (the search ends on the mating side's move), and `new` panics if
the FEN does not parse. `get_solutions()` returns a `ChessLines`; an empty one
means no forced mate was found within the horizon.

`get_solutions()` is unbounded in memory and is fine only for shallow
mates like the one above. It materialises *every* forced-mate line, and the
count explodes with depth - a mate in 12 yields over two million lines. For
anything deep, use `for_each_solution()`, which streams them, or
`mate_distance()` if you only need the distance.

Lines vary in length: the mating side always plays a fastest mate, but the
defender may play anything legal, so a defence that walks into a *quicker* mate
produces a *shorter* line. The forced-mate distance is therefore the length of
the longest line, never the shortest. `ChessLines`' `Display` sorts the
lines, so output is deterministic.

## UCI

Run the binary with no arguments to enter the UCI loop.

| Option | Type | Default | Range | Meaning |
|---|---|---|---|---|
| `Hash` | spin | 256 | 1–16384 | Transposition table size in MB. 128 if the machine has no transparent huge pages. |
| `MultiPV` | spin | 1 | 1–218 | Lines reported per search. Above 1, every optimal root move gets its own `info` line. |
| `Threads` | spin | 1 | 1–1024 | Threads for root-move search. Only `1` gives reproducible node counts. |

Searches are driven by `go mate N`, `go depth N`
(even values round down to odd), `go movetime`, or `go infinite`; `stop`
returns the best proof found so far.

## CLI

```bash
c4-e5-mate --fen FEN|@FILE [--max-ply N] [--format best|lines|pgn|dot] [--out FILE] [--no-progress] [--stats] [--memo-mb N] [--forced] [--profile-root] [--max-time SECONDS] [--threads N]
c4-e5-mate --epd EPD|@FILE [--max-mate N] [--limit N] [--verbose] [--max-time SECONDS] [--memo-mb N] [--threads N]
```

A bare argument is a value; a value prefixed with `@` is read from a file.
`--format` defaults to `best`, which prints the mate distance once followed by
every root move that achieves it:

```console
$ c4-e5-mate --fen "8/4k3/8/6K1/3Q4/8/8/8 w - - 0 1" --max-ply 7
mate in 4
Qd5
Kf5
```

The other formats are `lines` (every forced-mate line), `pgn`
(a PGN move tree with recursive annotation variations) and `dot` (the solution
DAG as Graphviz input). All formats write to standard output unless `--out
FILE` redirects them; progress and summary reporting go to standard error.

A progress bar is drawn on stderr while the search runs, when stderr is a
terminal; `--no-progress` suppresses it. `--stats` prints node counts, cache
hit/miss counts, and peak memory after the search; it is only available in
`--fen` mode.

> **Warning:** a single deep position can consume unbounded *time*. Memory
> stays near the configured table size, but there is no limit on how long a
> search may run. Use `--max-time` to bound one position, and `--max-mate` and
> `--limit` to bound how deep and how many are attempted in `--epd` mode.

### `--forced`: all-checks mates

`--forced` restricts the mating side to checking moves only; the defender still
plays anything legal. This is a different question, not a faster search: if
the fastest mate needs a quiet move, there is no all-checks mate at all. When
one does exist, it is at least as long as the ordinary forced mate, since
restricting your own options can never shorten one.

### `--memo-mb`: size of transposition table

The table is a fixed-size array, allocated once and never grown; it never
affects correctness, only speed - a smaller table simply recomputes more. The
default is 256 MB.

### `--threads`: parallel search

`--threads N` runs root moves across N threads; the default is 1. Correctness
is unaffected - threads change only the order work is done in, never the mate
distance or the set of optimal root moves found - but `--threads 1` is also
the only mode whose node count is reproducible, which is why every benchmark
in this repository is measured there.

The speedup is a property of the position, not a constant. Run `--profile-root` to see the distribution for your position.

## Limitations

- **Threefold repetition is not detected** (`cozy_chess::Board::status()`
  does not track it), so neither does this engine.
- **Castling is accepted** in either notation on input - standard UCI `e1c1`
  and cozy-chess's king-takes-rook `e1a1` - and always emitted as `e1c1`.
- Only mates for the side to move are found, so EPD `bm #-N` entries (where
  the side to move is mated) are unsupported.
- **`--max-ply` is capped at 127**, the deepest distance the transposition
  table can store. The CLI rejects larger values and the library panics on
  them.

## Testing

```bash
cargo test
```

runs the default suite in well under a minute. Most of that time is
`tests/cross_check.rs`, which validates the engine against a deliberately
simple full-width search written from scratch inside that same file - the
strongest guard here against a silently wrong mate distance, so it is not
opt-in.

The heavy suites are `#[ignore]`d and run on demand:

```bash
cargo test --release --test <name> -- --ignored --nocapture
```

They are the node-count benchmarks (`benchmark`, `dense_deep`) and two
corpus-driven suites (`corpus_111` in `benchmark`, and `ordering_eval`), which
read an external EPD file named by an environment variable and skip cleanly
when it is absent. See each file's own doc comment for what it asserts.
