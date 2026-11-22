# c4-e5-mate

A chess mate finder built on [`cozy-chess`](https://crates.io/crates/cozy-chess).
Given a position as a FEN string and a maximum depth in plies, it finds **every**
forced-mate line available to the side to move within that horizon. It ships as a
library plus two small binaries: a hard-coded demo and a runner for mate-track
EPD files.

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
cargo run --release -- --fen FEN|@FILE [--max-ply N] [--format best|lines|pgn|dot] [--out FILE] [--no-progress]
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

When stderr is a terminal, a progress bar is drawn in place while the search
runs. It shows the current depth, an estimated percentage (from the growth
ratio between completed depths), and an estimate of the time remaining. When
stderr is not a terminal, no bar is drawn and output stays clean. `--no-progress`
suppresses the bar even on a terminal.

> **Warning:** a single deep position can allocate gigabytes. Use `--max-mate`
> and `--limit` to bound how deep and how many positions are attempted.

## Performance and memory

Measured on a 31 GB machine, release build, one position at a time:

| mate in | plies | time | peak RSS |
|---|---|---|---|
| 2–3 | 3–5 | <1 ms | ~4 MB |
| 4 | 7 | ~0.1 s | ~21 MB |
| 7 | 13 | ~3.9 s | ~17 MB |

The full 111-entry mate-in-1-to-4 slice of `matetrackpv.epd` solves in about
4.0 s with a peak RSS of about 21 MB.

Memory is no longer the binding constraint, and the practical ceiling is
currently unknown. The figures above come from work that improved mate-in-7 from
572.9 s / 3.2 GB to 3.9 s / 17 MB; how far the current approach scales is
unmeasured.

## Limitations

- **Threefold repetition is not detected.** `cozy_chess::Board::status()` does not
  track it, so neither does this engine. Only reachable at `max_ply = 9` or deeper.
- **Castling is rendered in cozy-chess's king-takes-rook convention**, so long
  castling appears as `e1a1` rather than the standard UCI `e1c1`. Relevant when
  comparing output against external sources.
- Only mates for the side to move are found, so EPD `bm #-N` entries (where the
  side to move is mated) are unsupported.

## Testing

```bash
cargo test
```

The suite runs in about 11 s. The `tests/mate_in_1.rs` through
`tests/mate_in_5.rs` binaries assert exact expected mate lines, and
`tests/cross_check.rs` cross-checks the engine against an independent reference
solver on randomly generated positions. `speed_vs_reference` is `#[ignore]`d and
compares wall-clock times against that reference:

```bash
cargo test --release --test cross_check -- --ignored --nocapture
```

The dev profile deliberately sets `opt-level = 1`. At the default `opt-level = 0`
the suite takes about 269 s instead of about 11 s, because the compute-bound
search needs the optimizer to inline `cozy-chess`'s bitboard code. This is
intentional; do not remove it.

## License

MIT. See [LICENSE](LICENSE).
