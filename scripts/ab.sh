#!/bin/sh
# ab.sh — interleaved A/B wall-time comparison of two engine builds.
#
# Usage:
#   scripts/ab.sh BINARY_A BINARY_B [-n RUNS] [-- ENGINE_ARGS...]
#
# Example:
#   scripts/ab.sh /tmp/mate_a /tmp/mate_b -n 5 -- \
#     --fen '7q/1p1N3p/1pk1P1pr/1N3p2/1pP5/3p3p/3P1B1K/1bb2B2 w - - 0 1' --max-ply 13 --no-progress
#
# Wall time on this machine drifts ~10% within an hour, which is larger than
# most effects worth chasing. Two builds measured in separate batches read as a
# 10% regression; run alternately they were identical. Any drift therefore hits
# both builds equally only if the runs are interleaved A, B, A, B, ... — running
# all of A then all of B is the mistake this script exists to prevent.
#
# This is a reporting tool, not a gate: it exits 0 either way.

set -u

TIME=/usr/bin/time
TIME_FMT='%e'

usage() {
    echo "usage: ab.sh BINARY_A BINARY_B [-n RUNS] [-- ENGINE_ARGS...]" >&2
}

BIN_A=""
BIN_B=""
RUNS=5

# Parse options up to `--`; everything after `--` is passed verbatim to both
# binaries.
while [ $# -gt 0 ]; do
    case "$1" in
        -n)
            shift
            if [ $# -eq 0 ]; then
                echo "error: -n requires a value" >&2
                usage
                exit 2
            fi
            RUNS="$1"
            ;;
        --)
            # Leave the remaining arguments in "$@" rather than flattening them
            # into a string. A FEN contains spaces, so "$*" plus a later
            # unquoted expansion would split it into separate arguments and the
            # engine would receive `--fen 4k3/...` followed by stray `w - - 0 1`.
            shift
            break
            ;;
        *)
            if [ -z "$BIN_A" ]; then
                BIN_A="$1"
            elif [ -z "$BIN_B" ]; then
                BIN_B="$1"
            else
                echo "error: unexpected argument: $1" >&2
                usage
                exit 2
            fi
            ;;
    esac
    shift
done

if [ -z "$BIN_A" ] || [ -z "$BIN_B" ]; then
    echo "error: two binary paths are required" >&2
    usage
    exit 2
fi

if ! printf '%s' "$RUNS" | grep -Eq '^[0-9]+$' || [ "$RUNS" -lt 1 ]; then
    echo "error: -n must be a positive integer, got: $RUNS" >&2
    exit 2
fi

for bin in "$BIN_A" "$BIN_B"; do
    if [ ! -f "$bin" ]; then
        echo "error: binary not found: $bin" >&2
        exit 2
    fi
    if [ ! -x "$bin" ]; then
        echo "error: binary is not executable: $bin" >&2
        exit 2
    fi
done

# time_one BIN ENGINE_ARGS... -> prints the wall seconds to stdout.
#
# The engine arguments arrive as separate parameters and are forwarded with
# "$@", so a FEN containing spaces survives intact.
time_one() {
    bin="$1"
    shift
    "$TIME" -f "$TIME_FMT" "$bin" "$@" 2>&1 >/dev/null | awk 'NF { last = $1 } END { print last }'
}

# median LIST... -> prints the median.
#
# With an even count there is no single middle element; we take the LOWER of
# the two middle values. That is a deliberate, stated choice: it is the
# conservative estimate (never overstates the typical run) and it is well
# defined, which is what matters for a comparison tool.
median() {
    # shellcheck disable=SC2086
    printf '%s\n' $@ | sort -n | awk '
        { vals[NR] = $1 }
        END {
            if (NR == 0) { print "0"; exit }
            if (NR % 2 == 1) { print vals[(NR + 1) / 2] }
            else { print vals[NR / 2] }
        }
    '
}

# min LIST... -> prints the minimum.
min_of() {
    # shellcheck disable=SC2086
    printf '%s\n' $@ | sort -n | awk 'NR == 1 { print }'
}

TIMES_A=""
TIMES_B=""

# Strictly alternate: A, B, A, B, ... so any drift hits both equally.
i=1
while [ "$i" -le "$RUNS" ]; do
    t_a=$(time_one "$BIN_A" "$@")
    TIMES_A="$TIMES_A $t_a"
    t_b=$(time_one "$BIN_B" "$@")
    TIMES_B="$TIMES_B $t_b"
    i=$((i + 1))
done

MED_A=$(median $TIMES_A)
MED_B=$(median $TIMES_B)
MIN_A=$(min_of $TIMES_A)
MIN_B=$(min_of $TIMES_B)

# Median difference as a percentage of A's median, with sign.
DIFF_PCT=$(awk -v a="$MED_A" -v b="$MED_B" '
    BEGIN {
        if (a == 0) { print "0.0"; exit }
        printf "%+.1f", (b - a) / a * 100
    }
')

# Magnitude of the difference, for the drift caution.
MAG_PCT=$(awk -v p="$DIFF_PCT" 'BEGIN { printf "%.1f", (p < 0 ? -p : p) }')

echo "== A/B comparison: $RUNS run(s) each, interleaved A,B,A,B,..."
echo
echo "A: $BIN_A"
echo "  times (s):$TIMES_A"
echo "  median: $MED_A s   min: $MIN_A s"
echo
echo "B: $BIN_B"
echo "  times (s):$TIMES_B"
echo "  median: $MED_B s   min: $MIN_B s"
echo
echo "median difference: $DIFF_PCT% of A (B vs A)"

if awk -v m="$MAG_PCT" 'BEGIN { exit !(m < 3) }'; then
    echo
    echo "CAUTION: medians differ by less than 3%. That is within the drift"
    echo "observed on this machine (~10% within an hour); do not treat this"
    echo "as a result."
fi

# `/usr/bin/time -f %e` resolves to 0.01 s. On a sub-second case that is
# already several percent, so the percentage above is dominated by timer
# granularity rather than by the engine. Two identical binaries on a 0.11 s
# case reported a 9% difference during development, which is exactly the false
# signal this script exists to prevent.
if awk -v a="$MED_A" -v b="$MED_B" 'BEGIN { exit !(a < 1.0 || b < 1.0) }'; then
    echo
    echo "CAUTION: a median below 1 s is near the 0.01 s resolution of the"
    echo "timer, so the percentage above is mostly granularity. Use a deeper"
    echo "position, or compare the node counts below instead."
fi

# Node counts are deterministic: a difference there is real and far more
# meaningful than any timing, so run each binary once with --stats and compare.
nodes_of() {
    bin="$1"
    shift
    # The stats line is written to stderr, not stdout: duplicate stderr onto
    # the pipe first, then discard stdout.
    "$bin" "$@" --stats 2>&1 >/dev/null | awk '
        /nodes=/ {
            for (i = 1; i <= NF; i++) {
                if ($i ~ /^nodes=/) {
                    sub(/^nodes=/, "", $i)
                    print $i
                    exit
                }
            }
        }
    '
}

NODES_A=$(nodes_of "$BIN_A" "$@")
NODES_B=$(nodes_of "$BIN_B" "$@")

echo
echo "node counts (--stats, deterministic):"
echo "  A: ${NODES_A:-n/a}"
echo "  B: ${NODES_B:-n/a}"
echo "  node counts are deterministic, so a difference there is real and far more"
echo "  meaningful than the timing above."

if [ -n "$NODES_A" ] && [ -n "$NODES_B" ] && [ "$NODES_A" != "$NODES_B" ]; then
    echo
    echo "!! NODE COUNTS DIFFER: the builds are not semantically identical, so a"
    echo "!! timing comparison measures two different workloads."
fi

exit 0
