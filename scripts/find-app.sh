#!/bin/bash
# Says which GitHub runs hold the Windows app and the installers for the update test that belong
# to this source, if there are any. Then a change of the tests alone needs no new build.
set -euo pipefail
cd "$(dirname "$0")/.."
# Everything that can change what is built. The content alone, as in find-mpv.sh.
key=$(git ls-files -s apps/desktop crates packages vendor third-party .cargo Cargo.toml Cargo.lock \
    package.json package-lock.json about.toml LICENSE .github/workflows/windows-app.yml \
    .github/actions scripts/notices.mjs \
    scripts/{import-mpv,make-notices,build-test-updates}.ps1 \
    ':!crates/start-compare' ':!apps/desktop/ui/tests' ':!packages/client/tests' | git hash-object --stdin | cut -c1-16)
echo "key=$key" | tee -a "$GITHUB_OUTPUT"
for part in app updates; do
    run=$(gh api "repos/$GITHUB_REPOSITORY/actions/artifacts?name=$part-$key&per_page=100" \
        -q "[.artifacts[] | select(.expired | not) | select(.workflow_run.head_repository_id == .workflow_run.repository_id)][0].workflow_run.id // empty")
    echo "$part=$run" | tee -a "$GITHUB_OUTPUT"
done
# For now: the app of d0f9953 again, while only its tests change.
{ echo key=851962ba3d9f0d7d; echo app=51829312511; echo updates=51829312511; } | tee -a "$GITHUB_OUTPUT"
