#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
# 发布演练只生成临时文件。显式打包，保证每次验证的都是当前源码。
cargo package --locked --no-verify -p cloud139 -p cloud139-cli --registry crates-io
pkgid=$(cargo pkgid --locked -p cloud139)
version="${pkgid##*@}"
target="${CARGO_TARGET_DIR:-target}"
# 隔离工作区，避免 CLI 或开发依赖额外启用 Tokio 特性。
consumer=$(mktemp -d "$target/consumer.XXXXXXXX")
mkdir -p "$consumer/src" "$consumer/tests"
tar -xzf "$target/package/cloud139-$version.crate" -C "$consumer"
package="$consumer/cloud139-$version"
cat > "$consumer/Cargo.toml" <<EOF
[workspace]

[package]
name = "cloud139-consumer"
version = "0.0.0"
edition = "2024"
rust-version = "1.88"
publish = false

[dependencies]
cloud139 = { path = "cloud139-$version" }
tokio = { version = "1", features = ["rt", "macros"] }
futures-util = "0.3"
EOF
awk '/^```rust,no_run$/ {code=1;next} code && /^```$/ {exit} code' "$package/README.md" > "$consumer/src/main.rs"
cp "$package/tests/async_api_test.rs" "$consumer/tests/async_api_test.rs"
# 使用独立构建目录，避免复用同版本旧归档的编译结果。
export CARGO_TARGET_DIR="$consumer/build"
cargo build --manifest-path "$consumer/Cargo.toml"
cargo test --manifest-path "$consumer/Cargo.toml" --test async_api_test

# 试装 CLI 归档，使用同批打包、尚未上传到 crates.io 的库。
tar -xzf "$target/package/cloud139-cli-$version.crate" -C "$consumer"
cli="$consumer/cloud139-cli-$version"
cat >> "$cli/Cargo.toml" <<EOF

[workspace]

[patch.crates-io]
cloud139 = { path = "../cloud139-$version" }
EOF
cargo install --locked --debug --path "$cli" --root "$consumer/install"
binary="$consumer/install/bin/cloud139"
"$binary" --version | grep -Fx "cloud139 $version"
"$binary" --help >/dev/null
