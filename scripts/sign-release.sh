#!/bin/bash
# Signs the installer in release/ with the key in TAURI_SIGNING_PRIVATE_KEY, and adds the rest.
#
#   scripts/sign-release.sh version [notes.md]
set -euo pipefail
cd "$(dirname "$0")/.."
version=$1
# The version becomes part of the signature, so that an old file cannot pose as a new one.
npx tauri signer sign --app-version "$version" "$(ls "$PWD"/release/*"_${version}_x64-setup.exe")" > /dev/null
node scripts/release-files.mjs files release "$@"
ls -l release
