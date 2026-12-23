#!/usr/bin/env bash
# 重新生成仓库中提交的 SPIR-V 二进制文件。
#
# `crates/unbound-gpu/build.rs` 优先使用真实的 `slangc`，在缺少 Slang 工具链时
# 回退到 `shaders/spv/` 中的预编译二进制。该回退仅在二进制与 Slang 源码一致时
# 才正确，因此在着色器变更后需运行此脚本刷新。
#
# 用法：scripts/compile-shaders.sh [output-dir]

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(dirname "$here")"
shader_dir="$root/crates/unbound-gpu/shaders"
out_dir="${1:-$shader_dir/spv}"

if [ -n "${SLANGC:-}" ] && [ -x "$SLANGC" ]; then
    slangc="$SLANGC"
elif command -v slangc >/dev/null 2>&1; then
    slangc="$(command -v slangc)"
elif [ -n "${VULKAN_SDK:-}" ] && [ -x "$VULKAN_SDK/bin/slangc" ]; then
    slangc="$VULKAN_SDK/bin/slangc"
elif [ -x "${HOME:-}/.local/bin/slangc" ]; then
    slangc="$HOME/.local/bin/slangc"
else
    echo "slangc not found; install Slang or put it on PATH" >&2
    exit 1
fi

mkdir -p "$out_dir"

for src in "$shader_dir"/*.vert.slang "$shader_dir"/*.frag.slang "$shader_dir"/*.comp.slang; do
    base="$(basename "$src")"
    name="${base%.slang}"
    case "$name" in
        *.vert) stage=vertex ;;
        *.frag) stage=fragment ;;
        *.comp) stage=compute ;;
        *) continue ;;
    esac
    "$slangc" -target spirv -profile spirv_1_6 -matrix-layout-column-major -O3 \
        -I "$shader_dir" -stage "$stage" -entry main "$src" -o "$out_dir/$name.spv"
    echo "  $name.spv"
done

if command -v spirv-val >/dev/null 2>&1; then
    for blob in "$out_dir"/*.spv; do
        spirv-val --target-env vulkan1.3 "$blob"
    done
    echo "validated $(ls -1 "$out_dir"/*.spv | wc -l) modules"
fi
