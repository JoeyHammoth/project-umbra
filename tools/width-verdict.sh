#!/usr/bin/env bash
# The bootstrap campaign's width verdict, read out of its report for CI.
#
# A11's coverage rate is one threshold on `r = |ρ̂ − ρ_true| / σ̂`, so it cannot
# distinguish a map that is 10% too narrow from one that is 12× too narrow. The
# campaign therefore also records the whole distribution of `r`, and the
# criterion is that its 16th/50th/84th percentiles sit within 10% of the row the
# exact posterior produces on this model — 0.191 / 0.669 / 1.370, measured by
# `umbra posterior` in `docs/calibration/posterior-l0.md`.
#
# The report shows the half-normal's 0.500 / 0.674 / 1.000 beside that row as the
# Gaussian reference, because the distance between the two rows is itself the
# finding: a Huber–TV marginal is sharply peaked with heavy tails, and no correct
# method on this model reproduces a Gaussian posterior's shape. The reference in
# force is named in the line's `ref` field.
#
# Two campaigns publish such a row. The parametric bootstrap writes
# `bootstrap-width-verdict`, and `umbra posterior` writes `sampled-width-verdict`
# for the map read off its chain — the card's calibrated answer rather than an
# approximation of it. Either line is a verdict this tool can read, and its `ref`
# field names the reference row that was used:
#
#   <!-- bootstrap-width-verdict engine=a2 p16=2.41 p50=8.07 p84=23.85 ref=sampled factor=12.1 width_ok=false -->
#   <!-- sampled-width-verdict engine=sampled ref=sampled p16=0.191 p50=0.669 p84=1.370 factor=1.00 width_ok=true -->
#
# Reading it out of the prose would break the next time a sentence is reworded,
# which is the same reason `sbc-verdict.sh` exists.
#
# Prints the fields as space-separated `key=value` pairs on one line, so a
# workflow can split it straight into `$GITHUB_OUTPUT`.
#
# Exits 2 when the report carries no machine line or a field is missing: a
# calibration whose verdict cannot be read has to fail its job, not pass quietly.
#
# Usage: bash tools/width-verdict.sh <report.md>

set -uo pipefail

report=${1:-}
if [ -z "$report" ]; then
    echo "usage: $0 <report.md>" >&2
    exit 2
fi
if [ ! -f "$report" ]; then
    echo "no such report: $report" >&2
    exit 2
fi

# The line is wrapped in the source string, so join it back into one before
# matching: a report generated from a wrapped literal is still one verdict.
# One marker per line before matching: a report carries several verdict
# lines, and a greedy match would run from the first marker to the last arrow.
extract() {
    tr '\n' ' ' <"$report" \
        | sed 's/<!--/\n<!--/g' \
        | sed -n "s/.*<!-- $1 \\(.*\\) -->.*/\\1/p" \
        | tail -1 | tr -s ' ' | sed 's/^ *//;s/ *$//'
}
line=$(extract bootstrap-width-verdict)
if [ -z "$line" ]; then
    line=$(extract sampled-width-verdict)
fi
if [ -z "$line" ]; then
    echo "no bootstrap-width-verdict or sampled-width-verdict line in $report" >&2
    exit 2
fi

for field in engine p16 p50 p84 ref factor width_ok; do
    case " $line " in
        *" $field="*) ;;
        *)
            echo "bootstrap-width-verdict line has no $field: $line" >&2
            exit 2
            ;;
    esac
done

printf '%s\n' "$line"
