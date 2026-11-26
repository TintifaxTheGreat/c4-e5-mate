* More tests. Concrete gaps rather than a general wish: the 6,417 entries of
  `matetrackpv.epd` deeper than mate-in-4 are never attempted; PGN output is
  verified against only two positions; positions where the fifty-move rule
  denies the win are untested and would currently be reported as mates.
* Bound the transposition table. Memory is the limiting factor: a dense
  middlegame peaks at about 1.7 GB at 13 plies and cannot reach 15 plies at all.
  An unbounded `HashMap` turns that into an out-of-memory kill rather than a
  slowdown.
* Remove the duplicated search in `src/mate_finder/output.rs`. `write_pgn` runs
  its own copy of `eval_node`, so `--format pgn` misses every search
  optimisation, and the two copies must be kept in step by hand.
* Split `src/mate_finder/position.rs` (943 lines) and `src/cmd/cli.rs` (588) by
  responsibility.
* Detect threefold repetition. `cozy_chess::Board::status()` does not track it,
  so neither does the engine; reachable at `max_ply` 9 or deeper.
* A board is cloned for every move tried, because `cozy-chess` has no `unmake`.
  Unavoidable without a different move representation, so recorded rather than
  planned.
