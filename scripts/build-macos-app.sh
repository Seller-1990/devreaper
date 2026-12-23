#!/usr/bin/env bash
#
# Build a double-clickable DevReaper.app (and a drag-install .dmg) for macOS.
#
# The app is a menu-bar (tray) app: it starts the bundled `devreaper ui
# --no-open` local Web Console and renders it in its own WKWebView window
# (not the system browser). Closing the window hides it and keeps the tray.
#
# Usage:
#   bash scripts/build-macos-app.sh [options]
#
# Options:
#   --binary PATH   Use an already-built devreaper binary (skips cargo build).
#   --skip-build    Use an existing target/release devreaper binary.
#   --version X     Override the app version (default: from Cargo.toml).
#   -h, --help      Show this help.
#
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SELF="$SCRIPT_DIR/$(basename "${BASH_SOURCE[0]}")"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
ORIG_PWD="$PWD"
cd "$ROOT"

BINARY=""
SKIP_BUILD=0
VERSION=""

usage() {
    sed -n '2,15p' "$SELF" | sed 's/^# \{0,1\}//'
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --binary)
            [[ $# -ge 2 ]] || { echo "error: --binary needs a path" >&2; exit 1; }
            BINARY="$2"; shift 2 ;;
        --skip-build)
            SKIP_BUILD=1; shift ;;
        --version)
            [[ $# -ge 2 ]] || { echo "error: --version needs a value" >&2; exit 1; }
            VERSION="$2"; shift 2 ;;
        -h|--help)
            usage; exit 0 ;;
        *)
            echo "error: unknown option: $1" >&2; usage >&2; exit 1 ;;
    esac
done

# Resolve version (default: [package] version from Cargo.toml).
if [[ -z "$VERSION" ]]; then
    VERSION="$(awk -F'"' '/^version[[:space:]]*=/ { print $2; exit }' Cargo.toml)"
fi
if [[ -z "$VERSION" ]]; then
    echo "error: could not determine version; pass --version" >&2
    exit 1
fi
# 仅允许安全字符，避免注入进 Info.plist 的 sed 表达式。
if [[ ! "$VERSION" =~ ^[0-9A-Za-z._+-]+$ ]]; then
    echo "error: invalid version (allowed: 0-9 A-Z a-z . _ + -): $VERSION" >&2
    exit 1
fi

# Resolve the source binary.
resolve_binary() {
    if [[ -n "$BINARY" ]]; then
        # 相对路径按调用者当前目录解析（脚本随后已 cd 到仓库根目录）。
        if [[ "$BINARY" != /* ]]; then
            BINARY="$ORIG_PWD/$BINARY"
        fi
        if [[ ! -f "$BINARY" ]]; then
            echo "error: --binary path does not exist: $BINARY" >&2
            exit 1
        fi
        BIN="$BINARY"
        return
    fi

    local candidates=(
        "target/release/devreaper"
        "target/x86_64-apple-darwin/release/devreaper"
        "target/aarch64-apple-darwin/release/devreaper"
    )
    for c in "${candidates[@]}"; do
        if [[ -f "$c" ]]; then
            BIN="$c"
            return
        fi
    done

    if [[ "$SKIP_BUILD" -eq 1 ]]; then
        echo "error: --skip-build requested but no release binary found." >&2
        exit 1
    fi

    echo "==> Building release binary (cargo build --release --locked)…"
    PATH="$HOME/.cargo/bin:$PATH" cargo build --release --locked
    if [[ -f "target/release/devreaper" ]]; then
        BIN="target/release/devreaper"
    else
        echo "error: cargo build did not produce a binary." >&2
        exit 1
    fi
}

resolve_binary
[[ -f "$BIN" ]] || { echo "error: binary not found: $BIN" >&2; exit 1; }
echo "==> Binary: $BIN"
echo "==> Version: $VERSION"

DIST="dist/macos"
APP="$DIST/DevReaper.app"
DMG_STAGE="$DIST/dmg-stage"
DMG="dist/DevReaper-${VERSION}-macos-$(uname -m).dmg"

# Idempotent clean.
rm -rf "$APP" "$DMG_STAGE"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

# 编译 Swift 菜单栏应用（Cocoa + WebKit）。窗口内嵌 Web 控制台，不走系统浏览器。
SWIFTC="$(xcrun --find swiftc 2>/dev/null || command -v swiftc || true)"
if [[ -z "$SWIFTC" ]]; then
    echo "error: swiftc not found (install Xcode Command Line Tools)." >&2
    exit 1
fi
SDKROOT="$(xcrun --show-sdk-path 2>/dev/null || true)"

echo "==> Compiling launcher (Swift)…"
"$SWIFTC" -O -swift-version 5 \
    -target "$(uname -m)-apple-macos11.0" \
    ${SDKROOT:+-sdk "$SDKROOT"} \
    -framework Cocoa -framework WebKit \
    -o "$APP/Contents/MacOS/DevReaper" \
    macos/main.swift

echo "==> Copying devreaper binary into bundle…"
# 放在 Contents/Resources：与 Contents/MacOS/DevReaper 分属不同目录，避免在大小写
# 不敏感的文件系统（exFAT/APFS 默认）上 "DevReaper" 与 "devreaper" 撞名互相覆盖。
cp "$BIN" "$APP/Contents/Resources/devreaper"
chmod 755 "$APP/Contents/Resources/devreaper"

echo "==> Installing Info.plist…"
TMP_PLIST="$(mktemp "${TMPDIR:-/tmp}/devreaper-info.XXXXXX")"
sed "s=@VERSION@=${VERSION}=g" macos/Info.plist > "$TMP_PLIST"
cp "$TMP_PLIST" "$APP/Contents/Info.plist"
rm -f "$TMP_PLIST"

# --- Icon (best effort; never fails the build) -----------------------------
gen_icon() {
    local src=""
    if [[ -f assets/logo.png ]]; then
        src="assets/logo.png"
    elif [[ -f assets/logo.svg ]]; then
        src="assets/logo.svg"
    else
        echo "warning: no assets/logo.png or assets/logo.svg; skipping icon." >&2
        return 1
    fi

    local work
    work="$(mktemp -d "${TMPDIR:-/tmp}/devreaper-icon.XXXXXX")" || return 1
    local raster="$work/raster"
    mkdir -p "$raster"

    if ! qlmanage -t -s 1024 -o "$raster" "$src" >/dev/null 2>&1; then
        echo "warning: qlmanage failed to rasterize $src; skipping icon." >&2
        rm -rf "$work"; return 1
    fi
    local base
    base="$(ls "$raster"/*.png 2>/dev/null | head -n 1)"
    if [[ -z "$base" || ! -f "$base" ]]; then
        echo "warning: no PNG produced from $src; skipping icon." >&2
        rm -rf "$work"; return 1
    fi

    local iconset="$work/AppIcon.iconset"
    mkdir -p "$iconset"
    local spec
    for spec in \
        "16  icon_16x16.png" \
        "32  icon_16x16@2x.png" \
        "32  icon_32x32.png" \
        "64  icon_32x32@2x.png" \
        "128 icon_128x128.png" \
        "256 icon_128x128@2x.png" \
        "256 icon_256x256.png" \
        "512 icon_256x256@2x.png" \
        "512 icon_512x512.png" \
        "1024 icon_512x512@2x.png"; do
        local size="${spec%% *}"
        local name="${spec##* }"
        if ! sips -z "$size" "$size" "$base" --out "$iconset/$name" >/dev/null 2>&1; then
            echo "warning: sips failed for $name; skipping icon." >&2
            rm -rf "$work"; return 1
        fi
    done

    if ! iconutil -c icns "$iconset" -o "$APP/Contents/Resources/AppIcon.icns" >/dev/null 2>&1; then
        echo "warning: iconutil failed; skipping icon." >&2
        rm -rf "$work"; return 1
    fi

    rm -rf "$work"
    return 0
}

if gen_icon; then
    echo "==> Generated AppIcon.icns"
else
    echo "==> Continuing without an app icon."
fi

# 优先使用稳定的本地签名证书（TCC 权限可跨重建保留）；找不到则退回 ad-hoc。
SIGN_IDENTITY="${DEVREAPER_SIGN_IDENTITY:-DevReaper Local Signing}"
if security find-certificate -c "$SIGN_IDENTITY" "$HOME/Library/Keychains/login.keychain-db" >/dev/null 2>&1; then
    SIGN="$SIGN_IDENTITY"
    echo "==> Signing identity: $SIGN (stable)"
else
    SIGN="-"
    echo "warning: 未找到本地签名证书 \"$SIGN_IDENTITY\"，退回 ad-hoc；每次重编后 TCC 权限会重新询问。" >&2
    echo "         可先运行：bash scripts/setup-local-signing.sh" >&2
fi

echo "==> Codesigning bundle…"
if ! codesign --force --sign "$SIGN" "$APP/Contents/Resources/devreaper"; then
    echo "warning: codesign of bundled helper failed; continuing." >&2
fi
if ! codesign --force --deep --sign "$SIGN" "$APP"; then
    echo "warning: codesign failed; continuing (app may still run locally)." >&2
fi

echo "==> Building DMG…"
mkdir -p "$DMG_STAGE"
cp -R "$APP" "$DMG_STAGE/DevReaper.app"
ln -s /Applications "$DMG_STAGE/Applications"
mkdir -p dist
hdiutil create -volname DevReaper -fs HFS+ -srcfolder "$DMG_STAGE" \
    -ov -format UDZO "$DMG" >/dev/null

echo
echo "==> Done."
echo "App: $ROOT/$APP"
echo "DMG: $ROOT/$DMG"
echo
echo "sha256:"
shasum -a 256 "$APP/Contents/MacOS/DevReaper" "$DMG" 2>/dev/null || true
