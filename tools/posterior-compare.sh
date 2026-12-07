#!/usr/bin/env bash
# Whether a field posterior campaign is news against the recorded row.
#
# `docs/calibration/posterior-recorded.txt` holds one line per model. The line
# records the gates the criterion reads — `fits`, `mixed` and `contains_nominal`
# — and the dataset count they were measured at. A run is comparable only when
# it used at least as many datasets as the record: fewer datasets are weaker
# evidence and cannot overturn a decision.
#
# The width row itself is not compared here. It is the *reference* the bootstrap
# is judged against, so a campaign that moved it is already an issue for the
# reader; what this gate watches is whether the chain still converged, still fit
# the data, and still covered — the three things that make the row trustworthy.
#
# A run that disagrees with the record is the run that should move the line (and
# the doc it points at), which is why the gate reports a *change* rather than
# failing: a permanently red weekly job would say nothing after its first week.
#
# Prints `changed=true|false` on stdout and says why on stderr, so a workflow can
# append stdout to `$GITHUB_OUTPUT`.
#
# Exits 2 on a malformed invocation or a missing record file.
#
# Usage: bash tools/posterior-compare.sh <recorded.txt> <model> <datasets> \
#            <fits> <mixed> <contains_nominal>

set -uo pipefail

recorded=${1:-}
model=${2:-}
datasets=${3:-}
fits=${4:-}
mixed=${5:-}
contains=${6:-}
if [ -z "$recorded" ] || [ -z "$model" ] || [ -z "$datasets" ] || [ -z "$fits" ] ||
    [ -z "$mixed" ] || [ -z "$contains" ]; then
    echo "usage: $0 <recorded.txt> <model> <datasets> <fits> <mixed> <contains_nominal>" >&2
    exit 2
fi
case "$datasets" in
    '' | *[!0-9]*)
        echo "datasets must be a number, got '$datasets'" >&2
        exit 2
        ;;
esac
for flag in "$fits" "$mixed" "$contains"; do
    case "$flag" in
        true | false) ;;
        *)
            echo "gates must be true or false, got '$flag'" >&2
            exit 2
            ;;
    esac
done
if [ ! -f "$recorded" ]; then
    echo "no such file: $recorded" >&2
    exit 2
fi

entry=$(grep -E "^gates model=${model} datasets=[0-9]+ " "$recorded" | tail -1)
if [ -z "$entry" ]; then
    echo "recorded:  nothing for model $model" >&2
    echo "this is the first recorded $model row, so it is the one to record" >&2
    echo "changed=true"
    exit 0
fi

rec_gates=$(printf '%s\n' "$entry" | sed -n 's/.*\(fits=[a-z]* mixed=[a-z]* contains_nominal=[a-z]*\).*/\1/p')
rec_datasets=$(printf '%s\n' "$entry" | sed -n 's/.* datasets=\([0-9]*\).*/\1/p')
echo "recorded:  $rec_gates at $rec_datasets datasets, model $model" >&2
echo "this run:  fits=$fits mixed=$mixed contains_nominal=$contains at $datasets datasets" >&2
if [ "$datasets" -lt "$rec_datasets" ]; then
    echo "fewer datasets than the recorded run — cannot overturn it" >&2
    echo "changed=false"
elif [ "$rec_gates" = "fits=$fits mixed=$mixed contains_nominal=$contains" ]; then
    echo "unchanged" >&2
    echo "changed=false"
else
    echo "a gate moved" >&2
    echo "changed=true"
fi
