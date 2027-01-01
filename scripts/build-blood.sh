#!/usr/bin/env bash
# Build the optional Blood compute kernels and place them beside the engine
# binaries. Needs Blood 0.0.28 and Clang; see crates/cairn-blood/README.md.
# Usage: scripts/build-blood.sh [folder...]   (default: target/debug target/release)
set -euo pipefail

repo="$(cd -- "$(dirname -- "$0")/.." && pwd)"
case "$(uname -s)" in
  Darwin) library=libcairn_blood.dylib ;;
  *) library=libcairn_blood.so ;;
esac
if [ "$#" -eq 0 ]; then set -- "$repo/target/debug" "$repo/target/release"; fi
mkdir -p "$repo/target/blood" "$@"
( cd "$repo/crates/cairn-blood/blood" &&
  blood build cairn_blood --emit cdylib --release --opt 3 -o "$repo/target/blood/$library" )
for folder in "$@"; do
  cp -- "$repo/target/blood/$library" "$folder/"
  echo "Installed $folder/$library"
done
