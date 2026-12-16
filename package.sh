#!/bin/bash
# Makes dist/jot-linux-x86_64.tar.gz: a ready-made copy to share. Others unpack it and run ./install.sh.
set -eo pipefail
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:$PATH"

# Build for any x86-64 CPU from about 2013 on (AVX2), not just this one,
# and keep this machine's folder names out of the binary.
export GGML_NATIVE=OFF GGML_AVX=ON GGML_AVX2=ON GGML_FMA=ON GGML_F16C=ON GGML_BMI2=ON GGML_SSE42=ON
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target}/portable"
cargo build --release

version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
out=dist/jot-linux; rm -rf "$out"; mkdir -p "$out/resources"
install -m 755 "$CARGO_TARGET_DIR/release/jot" "$out/jot"
install -m 755 install.sh uninstall.sh "$out/"
install -m 644 resources/jot.png "$out/resources/"
install -m 644 README.md "$out/"
tar -C dist -czf "dist/jot-linux-x86_64-$version.tar.gz" jot-linux
rm -rf "$out"
echo "dist/jot-linux-x86_64-$version.tar.gz"
