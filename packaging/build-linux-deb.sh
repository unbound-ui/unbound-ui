#!/usr/bin/env bash
# 构建符合 FHS 规范的 Unbound UI Showcase Linux amd64 Debian 安装包（.deb）。
# 安装布局：/usr/lib/unbound-showcase/{showcase,showcase-updater}，软链至 /usr/bin/。
set -euo pipefail

REPO_ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="${1:-${RELEASE_VERSION:-}}"
TARGET_DIR="${2:-${TARGET_DIR:-${REPO_ROOT}/target/${RUST_TARGET:-x86_64-unknown-linux-gnu}/release}}"
OUT_DIR="${3:-${RELEASE_OUT_DIR:-${REPO_ROOT}/dist}}"

CLEAN_VERSION="$(printf '%s' "$VERSION" | sed 's/^v//' | tr -d '[:space:]')"
if [ -z "$CLEAN_VERSION" ]; then
    echo "Error: version must be provided via argument 1 or RELEASE_VERSION." >&2
    exit 1
fi

# Debian 版本规范：预发布连字符转为波浪号以确保排序正确（如 0.1.0-rc.1 -> 0.1.0~rc.1）
DEB_VERSION="$(printf '%s' "$CLEAN_VERSION" | sed 's/-/~/g')"

SHOWCASE_BIN="${TARGET_DIR}/showcase"
UPDATER_BIN="${TARGET_DIR}/showcase-updater"
ICON_SVG="${REPO_ROOT}/assets/icons/unbound-ui.svg"
DESKTOP_TMPL="${REPO_ROOT}/packaging/linux/unbound-showcase.desktop"
NOTICES_FILE="${REPO_ROOT}/THIRD_PARTY_NOTICES.md"

for req in "$SHOWCASE_BIN" "$UPDATER_BIN" "$ICON_SVG" "$DESKTOP_TMPL"; do
    if [ ! -f "$req" ]; then
        echo "Error: required input file not found: $req" >&2
        exit 1
    fi
done

if ! command -v dpkg-deb >/dev/null 2>&1; then
    echo "Error: dpkg-deb is required to build the .deb package." >&2
    exit 1
fi

mkdir -p "$OUT_DIR"

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

PKG_ROOT="${WORK_DIR}/unbound-showcase_${CLEAN_VERSION}_amd64"
mkdir -p \
    "${PKG_ROOT}/DEBIAN" \
    "${PKG_ROOT}/usr/lib/unbound-showcase" \
    "${PKG_ROOT}/usr/bin" \
    "${PKG_ROOT}/usr/share/applications" \
    "${PKG_ROOT}/usr/share/icons/hicolor/scalable/apps" \
    "${PKG_ROOT}/usr/share/doc/unbound-showcase"

install -m 0755 "$SHOWCASE_BIN" "${PKG_ROOT}/usr/lib/unbound-showcase/showcase"
install -m 0755 "$UPDATER_BIN" "${PKG_ROOT}/usr/lib/unbound-showcase/showcase-updater"

ln -sf /usr/lib/unbound-showcase/showcase "${PKG_ROOT}/usr/bin/unbound-showcase"
ln -sf /usr/lib/unbound-showcase/showcase-updater "${PKG_ROOT}/usr/bin/unbound-showcase-updater"

sed 's|@EXEC_PATH@|/usr/bin/unbound-showcase|g' "$DESKTOP_TMPL" > "${PKG_ROOT}/usr/share/applications/unbound-showcase.desktop"
chmod 0644 "${PKG_ROOT}/usr/share/applications/unbound-showcase.desktop"

install -m 0644 "$ICON_SVG" "${PKG_ROOT}/usr/share/icons/hicolor/scalable/apps/unbound-showcase.svg"
if [ -f "$NOTICES_FILE" ]; then
    install -m 0644 "$NOTICES_FILE" "${PKG_ROOT}/usr/share/doc/unbound-showcase/THIRD_PARTY_NOTICES.md"
fi

# 边界断言：严禁误打包 gallery 或 uipi-probe
for forbidden in gallery uipi-probe; do
    if [ -e "${PKG_ROOT}/usr/lib/unbound-showcase/${forbidden}" ]; then
        echo "Error: forbidden binary detected in .deb package root: ${forbidden}" >&2
        exit 1
    fi
done

INSTALLED_SIZE_KB="$(du -sk "${PKG_ROOT}/usr" | awk '{print $1}')"

cat > "${PKG_ROOT}/DEBIAN/control" << EOF
Package: unbound-showcase
Version: ${DEB_VERSION}
Section: devel
Priority: optional
Architecture: amd64
Installed-Size: ${INSTALLED_SIZE_KB}
Depends: libc6, libvulkan1
Maintainer: Unbound UI <maintainers@unbound-ui.dev>
Homepage: https://github.com/unbound-ui/unbound-ui
Description: Interactive component gallery and reference showcase for Unbound UI
 Unbound UI Showcase demonstrates GPU-rendered Fluent controls, theme switching,
 accessibility, and self-update workflows built with the Unbound UI framework.
EOF
chmod 0644 "${PKG_ROOT}/DEBIAN/control"

DEB_OUT="${OUT_DIR}/unbound-showcase_${CLEAN_VERSION}_amd64.deb"
dpkg-deb --build --root-owner-group "$PKG_ROOT" "$DEB_OUT"

echo "Built Linux .deb package: $DEB_OUT"
dpkg-deb --info "$DEB_OUT"
dpkg-deb --contents "$DEB_OUT"
