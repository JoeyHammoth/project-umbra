#!/usr/bin/env bash
# Sets up a fresh UMBRA dev container (Codespaces or a local devcontainer).
#
# The wasm-bindgen CLI version is read from Cargo.lock rather than written here
# a second time: a CLI that drifts from the crate emits glue that does not match
# the core it wraps (docs/DEVELOPMENT.md, web/scripts/build-wasm.mjs).
set -euo pipefail

cd "$(dirname "$0")/.."

WASM_BINDGEN_VERSION="$(
  sed -n '/^name = "wasm-bindgen"$/{n;s/^version = "\(.*\)"$/\1/p;q;}' Cargo.lock
)"
if [ -z "$WASM_BINDGEN_VERSION" ]; then
  echo "could not read the wasm-bindgen version from Cargo.lock" >&2
  exit 1
fi

rustup target add wasm32-unknown-unknown

if ! command -v wasm-bindgen >/dev/null 2>&1 ||
  [ "$(wasm-bindgen --version | awk '{print $2}')" != "$WASM_BINDGEN_VERSION" ]; then
  cargo install wasm-bindgen-cli --version "$WASM_BINDGEN_VERSION" --locked
fi

(cd web && npm ci --no-audit --no-fund)

echo "UMBRA dev container ready: rustc $(rustc --version), node $(node --version), wasm-bindgen $WASM_BINDGEN_VERSION"
