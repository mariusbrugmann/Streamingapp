#!/bin/bash
# Says which GitHub run holds the libmpv that belongs to third-party/mpv, if there is one:
# `key` names the build and `run` is empty when it has to be built first.
set -euo pipefail
cd "$(dirname "$0")/.."
# The content alone, whatever Git does to line ends on Windows.
key=$(git ls-files -s third-party/mpv/{build.sh,sources.txt} | git hash-object --stdin | cut -c1-16)
run=$(gh api "repos/$GITHUB_REPOSITORY/actions/artifacts?name=libmpv-$key&per_page=100" \
    -q "[.artifacts[] | select(.expired | not) | select(.workflow_run.head_repository_id == .workflow_run.repository_id)][0].workflow_run.id // empty")
# For a release, whatever is there does not count.
[[ ${FRESH:-} == true ]] && run=
echo "key=$key" | tee -a "$GITHUB_OUTPUT"
echo "run=$run" | tee -a "$GITHUB_OUTPUT"
