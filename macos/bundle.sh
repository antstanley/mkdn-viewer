#!/usr/bin/env bash
set -euo pipefail

# Builds MkdnViewer.app (optimized for Apple Silicon ARM64), generates AppIcon.icns,
# ad-hoc codesigns the bundle, and optionally installs it to /Applications + CLI symlink.
#
# Usage:
#   ./macos/bundle.sh              # Build dist/MkdnViewer.app
#   ./macos/bundle.sh --install    # Build, copy to /Applications, link CLI, register with Launch Services

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="MkdnViewer"
BIN_NAME="mkdn-viewer"
TARGET="aarch64-apple-darwin"
DIST_DIR="$ROOT_DIR/dist"
APP_BUNDLE="$DIST_DIR/${APP_NAME}.app"
CONTENTS="$APP_BUNDLE/Contents"
MACOS_DIR="$CONTENTS/MacOS"
RESOURCES_DIR="$CONTENTS/Resources"

INSTALL=false
if [[ "${1:-}" == "--install" ]]; then
    INSTALL=true
fi

echo "==> Building release binary for $TARGET (Apple Silicon ARM64)..."
cd "$ROOT_DIR"
cargo build --release --target "$TARGET"

BIN_PATH="$ROOT_DIR/target/$TARGET/release/$BIN_NAME"
if [[ ! -f "$BIN_PATH" ]]; then
    BIN_PATH="$ROOT_DIR/target/release/$BIN_NAME"
fi

echo "==> Assembling $APP_BUNDLE..."
rm -rf "$APP_BUNDLE"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"

cp "$BIN_PATH" "$MACOS_DIR/$BIN_NAME"
chmod +x "$MACOS_DIR/$BIN_NAME"
cp "$ROOT_DIR/macos/Info.plist" "$CONTENTS/Info.plist"

# Generate multi-resolution macOS AppIcon.icns directly from assets/icon/icon.svg
ICON_SVG="$ROOT_DIR/assets/icon/icon.svg"
echo "==> Generating macOS AppIcon.icns..."
"$BIN_PATH" --build-icns "$ICON_SVG" "$RESOURCES_DIR/AppIcon.icns"

echo "==> Ad-hoc codesigning $APP_BUNDLE for Apple Silicon..."
codesign --force --deep --sign - "$APP_BUNDLE"

echo "==> Built: $APP_BUNDLE"

if [[ "$INSTALL" == "true" ]]; then
    DEST_APP="/Applications/${APP_NAME}.app"
    echo "==> Installing to $DEST_APP..."
    rm -rf "$DEST_APP"
    cp -R "$APP_BUNDLE" "$DEST_APP"

    # Register bundle with macOS Launch Services so Finder immediately recognizes it
    LSREGISTER="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
    if [[ -x "$LSREGISTER" ]]; then
        "$LSREGISTER" -f "$DEST_APP"
    fi

    # Install CLI symlink into ~/.local/bin (or /usr/local/bin if writable)
    CLI_DIR="$HOME/.local/bin"
    if [[ -w "/usr/local/bin" ]]; then
        CLI_DIR="/usr/local/bin"
    fi
    mkdir -p "$CLI_DIR"
    ln -sf "$DEST_APP/Contents/MacOS/$BIN_NAME" "$CLI_DIR/$BIN_NAME"

    echo ""
    echo "Installed!"
    echo "  App bundle : $DEST_APP"
    echo "  CLI binary : $CLI_DIR/$BIN_NAME"
    echo ""
    echo "To set MkdnViewer as your default macOS Markdown viewer, run:"
    echo "  ./macos/set-default.sh"
fi
