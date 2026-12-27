#!/bin/sh
set -e
DIR="$(cd "$(dirname "$0")" && pwd)"
if [ ! -f "$DIR/crates/linstitch-core/target/release/liblinstitch_core.so" ]; then
    make -C "$DIR" core
fi
exec env PYTHONPATH="$DIR/app" python3 -m linstitch "$@"
