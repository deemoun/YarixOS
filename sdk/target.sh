# Source from the SDK drivers. Mirror xtask's freestanding x86 fallback.
case "${YARIX_ARCH:-}" in
    arm64|aarch64) target=aarch64-unknown-none ;;
    x86_64)
        target=
        for version in 1.100.1 1.100.0; do
            installed=$(rustup target list --installed --toolchain "$version" 2>/dev/null || :)
            for candidate in x86_64-unknown-none x86_64-unknown-linux-gnu; do
                if printf '%s\n' "$installed" | grep -qx "$candidate"; then
                    target=$candidate
                    export RUSTUP_TOOLCHAIN=$version
                    break 2
                fi
            done
        done
        [ -n "$target" ] || { echo "Install the x86_64-unknown-none Rust target" >&2; exit 1; }
        RUSTFLAGS='--cfg yarix_freestanding -C linker=rust-lld -C linker-flavor=ld.lld -C relocation-model=static -C code-model=large -C no-redzone=yes -C panic=abort -C link-arg=-static -C link-arg=--no-dynamic-linker -C link-arg=-z -C link-arg=separate-code -C link-arg=--image-base=0x400000000 -C link-arg=--strip-all'
        if [ "$target" = x86_64-unknown-linux-gnu ]; then
            RUSTFLAGS="$RUSTFLAGS -Aexplicit_builtin_cfgs_in_flags --cfg target_os=\"none\""
        fi
        unset CARGO_ENCODED_RUSTFLAGS
        export RUSTFLAGS ;;
    "") target=${YARIX_RUST_TARGET:-aarch64-unknown-none} ;;
    *) echo "Unsupported YARIX_ARCH" >&2; exit 2 ;;
esac
