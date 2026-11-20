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

- **`c4-e5-mate`** (`src/main.rs`) solves a hard-coded position at 11 plies and
  prints the elapsed time and every mate line.
- **`epd_suite`** (`src/bin/epd_suite.rs`) runs the engine over a mate-track EPD
  file. The `epd` module parses each line's FEN and `bm #N` / `PV` opcodes and
  resolves the principal variation against the engine's legal moves.

```bash
cargo run --release --bin epd_suite -- <file> [--max-mate N] [--limit N] [--verbose]
```

> **Warning:** a single deep position can allocate gigabytes. Use `--max-mate`
> and `--limit` to bound how deep and how many positions are attempted.

## Performance and memory

Measured on a 31 GB machine, release build, one position at a time:

| mate in | plies | time | peak RSS |
|---|---|---|---|
| 2–3 | 3–5 | <1 ms – 42 ms | ~10 MB |
| 4 | 7 | up to 15 s | ~815 MB |
| 5 | 9 | 7–35 s | ~3.25 GB |
| 6 | 11 | minutes | ~8 GB |
| 7+ | 13+ | — | exceeds 31 GB |

Memory, not time, is the binding constraint. It grows roughly **4× per additional
move** because the search memoises every node at every remaining depth. The
practical ceiling is **mate-in-5**; mate-in-6 is an opt-in experiment. Mate-in-7
and deeper are not reachable by waiting longer — only by changing the algorithm
(for example, a fixed-size transposition table with replacement instead of an
unbounded `HashMap`).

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
