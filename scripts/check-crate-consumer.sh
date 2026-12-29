#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
# 发布演练只生成临时文件。显式打包，保证每次验证的都是当前源码。
packages=(cloud139 cloud139-interactive cloud139-cli)
package_args=()
for package_name in "${packages[@]}"; do
    package_args+=(-p "$package_name")
done
cargo package --locked --no-verify "${package_args[@]}" --registry crates-io
pkgid=$(cargo pkgid --locked -p cloud139)
version="${pkgid##*@}"
target="${CARGO_TARGET_DIR:-target}"
# 隔离工作区，避免 CLI 或开发依赖额外启用 Tokio 特性。
consumer=$(mktemp -d "$target/consumer.XXXXXXXX")
mkdir -p "$consumer/src" "$consumer/tests"
for package_name in "${packages[@]}"; do
    package_id=$(cargo pkgid --locked -p "$package_name")
    if [[ "${package_id##*@}" != "$version" ]]; then
        echo "$package_name 的版本与 cloud139 $version 不一致" >&2
        exit 1
    fi
    tar -xzf "$target/package/$package_name-$version.crate" -C "$consumer"
done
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

# 验证交互库的归档依赖，再使用同批归档试装 CLI。
interactive="$consumer/cloud139-interactive-$version"
cat >> "$interactive/Cargo.toml" <<EOF

[workspace]

[patch.crates-io]
cloud139 = { path = "../cloud139-$version" }
EOF
cargo check --manifest-path "$interactive/Cargo.toml"

cli="$consumer/cloud139-cli-$version"
cat >> "$cli/Cargo.toml" <<EOF

[workspace]

[patch.crates-io]
cloud139 = { path = "../cloud139-$version" }
cloud139-interactive = { path = "../cloud139-interactive-$version" }
EOF
cargo install --locked --debug --path "$cli" --root "$consumer/install"
binary="$consumer/install/bin/cloud139"
"$binary" --version | grep -Fx "cloud139 $version"
"$binary" --help >/dev/null
"$binary" interactive --help | grep -F -- "--server"
"$binary" interactive --help | grep -F -- "--connect"
# 在归档目录单独运行 CLI 单元测试，确保无需仓库中的辅助文件。
cargo test --manifest-path "$cli/Cargo.toml" --bin cloud139
