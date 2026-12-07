#!/usr/bin/env bash
# The field posterior campaign's verdict, read out of its report for CI.
#
# `umbra posterior` publishes the `r` row that #108's first criterion is stated
# against, so the row is not a number in a document that nothing re-checks: this
# script reads it out of the report the campaign just wrote.
#
# The campaign writes one machine-readable line:
#
#   <!-- posterior-verdict model=l0 beta=1000 datasets=3 coverage=0.6895 ... fits=true mixed=true width_p16=0.191 width_p50=0.669 width_p84=1.370 gaussian_ok=false -->
#
# The gates are `fits` (the sampled mean's Poisson NLL is not materially worse
# than the truth's), `mixed` (`R̂` under 1.1 on every dataset, *and* the fit
# gate — two chains can agree with each other in the same wrong valley), and
# `contains_nominal` (the sampled coverage interval holds 68.27%). `gaussian_ok`
# is a diagnostic, not a gate: this model's posterior is not Gaussian and the
# row exists because of that.
#
# Reading any of it out of the prose would break the next time a sentence is
# reworded, which is the same reason `sbc-verdict.sh` and `width-verdict.sh`
# exist.
#
# Prints the fields as space-separated `key=value` pairs on one line, so a
# workflow can split it straight into `$GITHUB_OUTPUT`.
#
# Exits 2 when the report carries no machine line or a field is missing: a
# calibration whose verdict cannot be read has to fail its job, not pass quietly.
#
# Usage: bash tools/posterior-verdict.sh <report.md>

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
# One marker per line before matching, so a second verdict elsewhere in the
# report cannot be swallowed by a greedy capture.
line=$(tr '\n' ' ' <"$report" \
    | sed 's/<!--/\n<!--/g' \
    | sed -n 's/.*<!-- posterior-verdict \(.*\) -->.*/\1/p' \
    | tail -1 | tr -s ' ' | sed 's/^ *//;s/ *$//')
if [ -z "$line" ]; then
    echo "no posterior-verdict line in $report" >&2
    exit 2
fi

for field in model beta datasets coverage low high contains_nominal rhat nll_excess \
    tau tau_truth fits mixed width_p16 width_p50 width_p84 width_ok gaussian_ok; do
    case " $line " in
        *" $field="*) ;;
        *)
            echo "posterior-verdict line has no $field: $line" >&2
            exit 2
            ;;
    esac
done

printf '%s\n' "$line"
