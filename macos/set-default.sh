#!/usr/bin/env bash
set -euo pipefail

# Associates MkdnViewer.app as the default macOS application for Markdown documents
# (and optionally SVG files with --include-svg) using Apple's native NSWorkspace API.
#
# Usage:
#   ./macos/set-default.sh                 # Set default for Markdown (.md, .markdown, .mkdn, .mdx, ...)
#   ./macos/set-default.sh --include-svg   # Also set default for .svg files

APP_PATH="/Applications/MkdnViewer.app"
INCLUDE_SVG="false"

for arg in "$@"; do
    case "$arg" in
        --include-svg) INCLUDE_SVG="true" ;;
        *)
            if [[ -d "$arg" ]]; then
                APP_PATH="$arg"
            fi
            ;;
    esac
done

if [[ ! -d "$APP_PATH" ]]; then
    echo "Error: $APP_PATH not found. Run ./macos/bundle.sh --install first." >&2
    exit 1
fi

echo "==> Setting $APP_PATH as default Markdown viewer..."

swift - "$APP_PATH" "$INCLUDE_SVG" <<'SWIFT'
import AppKit
import Foundation
import UniformTypeIdentifiers

let appPath = CommandLine.arguments[1]
let includeSvg = CommandLine.arguments[2] == "true"
let appURL = URL(fileURLWithPath: appPath)

var extensions = ["md", "markdown", "mkdn", "mdown", "mkd", "mdx", "mdtxt", "mdtext"]
if includeSvg {
    extensions.append("svg")
}

var types: [UTType] = []
if let mdType = UTType("net.daringfireball.markdown") {
    types.append(mdType)
}
for ext in extensions {
    if let ut = UTType(filenameExtension: ext), !types.contains(ut) {
        types.append(ut)
    }
}

let group = DispatchGroup()
for ut in types {
    group.enter()
    NSWorkspace.shared.setDefaultApplication(at: appURL, toOpen: ut) { error in
        if let error = error {
            fputs("Warning: could not set default for \(ut.identifier): \(error.localizedDescription)\n", stderr)
        } else {
            print("  ✓ Associated \(ut.identifier)")
        }
        group.leave()
    }
}
group.wait()
SWIFT

echo "==> Done! Double-clicking .md files in Finder will now open in MkdnViewer."
