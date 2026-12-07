#!/usr/bin/env bash
# The bootstrap campaign's width verdict, read out of its report for CI.
#
# A11's coverage rate is one threshold on `r = |ρ̂ − ρ_true| / σ̂`, so it cannot
# distinguish a map that is 10% too narrow from one that is 12× too narrow. The
# campaign therefore also records the whole distribution of `r`, and the
# criterion is that its 16th/50th/84th percentiles sit within 10% of the
# half-normal's 0.500 / 0.674 / 1.000 — the shape a Gaussian posterior of the
# right width has by construction.
#
# The campaign writes that verdict as one machine-readable line:
#
#   <!-- bootstrap-width-verdict engine=a2 p16=2.41 p50=8.07 p84=23.85 factor=12.0 width_ok=false -->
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
line=$(tr '\n' ' ' <"$report" | sed -n 's/.*<!-- bootstrap-width-verdict \(.*\) -->.*/\1/p' | tail -1)
if [ -z "$line" ]; then
    echo "no bootstrap-width-verdict line in $report" >&2
    exit 2
fi

for field in engine p16 p50 p84 factor width_ok; do
    case " $line " in
        *" $field="*) ;;
        *)
            echo "bootstrap-width-verdict line has no $field: $line" >&2
            exit 2
            ;;
    esac
done

printf '%s\n' "$line"
