#!/bin/sh
set -eu
PROJECT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
LAB_DIR=$(CDPATH= cd -- "$PROJECT_DIR/.." && pwd)
if [ ! -d "$LAB_DIR/.tools/rustup" ] || [ ! -x "$LAB_DIR/.tools/cargo/bin/cargo" ]; then
    printf '%s\n' 'The isolated lab toolchain or volume is unavailable.' >&2
    exit 1
fi
cd "$PROJECT_DIR"
export CARGO_HOME="$LAB_DIR/.tools/cargo"
export RUSTUP_HOME="$LAB_DIR/.tools/rustup"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PROJECT_DIR/.cargo/target}"
exec "$LAB_DIR/.tools/cargo/bin/cargo" +1.90.0 "$@"
