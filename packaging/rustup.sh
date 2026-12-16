#!/bin/sh
# Installs stable Rust with rustup, inside a build container (SPEC: Rust
# comes from rustup). Source it so `cargo` is on the PATH afterwards.
set -eu
if ! command -v cargo >/dev/null 2>&1; then
    curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
fi
. "$HOME/.cargo/env"
