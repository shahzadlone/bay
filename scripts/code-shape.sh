#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
revision=9c9d52ae78eb5075aac63994ddff08d16b6c9fdf
source_dir="$PWD/.build/defra-guides"
export CARGO_INSTALL_ROOT="$PWD/.build/dylint"
export PATH="$CARGO_INSTALL_ROOT/bin:$PATH"
if [[ ${1:-} == setup && ! -d $source_dir ]]; then
    git init -q "$source_dir"
    git -C "$source_dir" sparse-checkout set tools/code-shape .github/scripts
    git -C "$source_dir" remote add origin https://github.com/sourcenetwork/defradb.rs
    git -C "$source_dir" fetch --depth=1 --filter=blob:none origin "$revision"
    git -C "$source_dir" checkout --detach FETCH_HEAD
fi
[[ $(git -C "$source_dir" rev-parse HEAD) == "$revision" ]] || { echo 'Expected the pinned DefraDB.rs checkout. Run setup.' >&2; exit 1; }
git -C "$source_dir" diff --quiet HEAD -- tools/code-shape .github/scripts || { echo 'Modified lint sources' >&2; exit 1; }
case ${1:-native} in
    title) exec bash "$source_dir/.github/scripts/validate-title.sh" "$2" ;;
    setup)
        nightly=$(awk -F '"' '/^channel =/ {print $2}' "$source_dir/tools/code-shape/rust-toolchain.toml")
        version=$(awk -F '"' '/^dylint_linting =/ {sub(/^=/,"",$2); print $2}' "$source_dir/tools/code-shape/Cargo.toml")
        rustup toolchain install "$nightly" --profile minimal --component rustc-dev,llvm-tools-preview,rust-src,rustfmt,clippy
        cargo +"$nightly" install cargo-dylint dylint-link --version "$version" --locked --root "$CARGO_INSTALL_ROOT"
        exit ;;
    native) ;;
    *) echo 'usage: bash scripts/code-shape.sh [setup|native|title SUBJECT]' >&2; exit 2 ;;
esac
cargo metadata --locked --no-deps --format-version 1 | jq -e 'all(.packages[].dependencies[]; .name != "anyhow" and .name != "eyre" and .name != "color-eyre")' >/dev/null
export DYLINT_RUSTFLAGS='-A defra_code_shape -D unfulfilled_lint_expectations -D inline_generic_bounds -D anonymous_callback -D callback_lifetime_name -D manual_error_impl -D untyped_error -D erased_error_signature -D test_result -D crate_result'
export CARGO_TARGET_DIR="$PWD/target/code-shape" DYLINT_DRIVER_PATH="$PWD/target/code-shape/drivers" CARGO_INCREMENTAL=0
mkdir -p "$DYLINT_DRIVER_PATH"
unset RUSTC_WRAPPER RUSTC_WORKSPACE_WRAPPER
cargo dylint --all --fail-on-no-libraries --workspace -- --all-targets --all-features --locked
