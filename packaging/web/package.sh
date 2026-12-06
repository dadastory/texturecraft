#!/usr/bin/env bash
# Build the browser version and zip it:  $DIST/texturecraft-web-<version>.zip
#
# Usage: packaging/web/package.sh [--skip-build]
#
# Needs: trunk 0.22.2 or newer and the wasm32-unknown-unknown
# target. The zip holds a self-contained static site in texturecraft-web-<version>/ that works
# from any URL path and inside an <iframe>. Hosting notes: packaging/web/README.md.
set -euo pipefail
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"
HERE="$ROOT/packaging/web"

if [[ "${1:-}" != "--skip-build" ]]; then
  command -v trunk >/dev/null || { echo "error: trunk not found (cargo install trunk --locked)" >&2; exit 1; }
  (cd "$ROOT/apps/texturecraft-web" && trunk build --release)
fi

SITE="$ROOT/dist/web"
[[ -f "$SITE/index.html" ]] || { echo "error: $SITE/index.html missing; run without --skip-build" >&2; exit 1; }
for asset in "$ROOT/vendor/egui-phosphor/res/Phosphor.ttf" "$ROOT/assets/hdr/studio_small_09_512.hdr"; do
  packaged="$SITE/$(basename "$asset")"
  if ! cmp -s "$asset" "$packaged"; then
    echo "error: missing or stale browser asset $packaged; rebuild the site" >&2
    exit 1
  fi
done
# Paths must be relative so the site works under any prefix (public_url = "./" in Trunk.toml).
if grep -Eq '(src|href)="/[^/]' "$SITE/index.html"; then
  echo "error: $SITE/index.html has root-absolute URLs; it would break when served from a sub-path" >&2
  exit 1
fi

# Trunk 0.22.2 compresses the release WASM in place and its generated loader decodes it.
# Reject old Trunk builds or stale --skip-build directories.
if ! grep -Fq "DecompressionStream('gzip')" "$SITE/index.html"; then
  echo "error: missing Trunk gzip loader; rebuild with Trunk 0.22.2 or newer" >&2
  exit 1
fi

# Size gate: Cloudflare Pages/Workers reject any single file over 25 MiB, and other
# hosts and CDNs have similar caps. Fail well before that so a regression shows up here, not at
# upload time. Override with TEXTURECRAFT_WASM_MAX_BYTES only to investigate.
MAX_WASM_BYTES=$((10#${TEXTURECRAFT_WASM_MAX_BYTES:-25165824})) # 24 MiB
WASM_COUNT=0
for wasm in "$SITE"/*.wasm; do
  [[ -f "$wasm" ]] || continue
  WASM_COUNT=$((WASM_COUNT + 1))
  gzip -t "$wasm" || { echo "error: $wasm is not a valid gzip stream" >&2; exit 1; }
  size=$(wc -c <"$wasm" | tr -d ' ')
  echo "$(basename "$wasm"): $size bytes ($((size / 1048576)) MiB; limit $MAX_WASM_BYTES)"
  if [[ "$size" -gt "$MAX_WASM_BYTES" ]]; then
    echo "error: $(basename "$wasm") is $size bytes, over the $MAX_WASM_BYTES-byte limit (Cloudflare's per-file cap is 25 MiB)" >&2
    # Where the bytes go: the optimized file has no function names, so the crate breakdown reads
    # cargo's own output (before wasm-bindgen and wasm-opt), which keeps them. Best effort only.
    report="$HERE/wasm_size_report.py"
    if command -v python3 >/dev/null && [[ -f "$report" ]]; then
      raw="$CARGO_TARGET_DIR/wasm32-unknown-unknown/wasm-release/texturecraft-web.wasm"
      if [[ -f "$raw" ]]; then
        echo "--- largest crates and functions in cargo's output (before wasm-opt) ---" >&2
        python3 "$report" "$raw" >&2 || true
      fi
    fi
    exit 1
  fi
done
[[ "$WASM_COUNT" -gt 0 ]] || { echo "error: no .wasm in $SITE" >&2; exit 1; }

NAME="texturecraft-web-$VERSION"
WORK="$CARGO_TARGET_DIR/web-package"
rm -rf "$WORK"
mkdir -p "$WORK/$NAME"
cp -R "$SITE/." "$WORK/$NAME/"
# Sample server configs (MIME type, caching, compression); harmless where unused.
cp "$HERE/_headers" "$HERE/.htaccess" "$WORK/$NAME/"
cp "$HERE/README.md" "$WORK/$NAME/HOSTING.md"
copy_docs "$WORK/$NAME"
rm -f "$DIST/$NAME.zip"
(cd "$WORK" && zip -qr9 "$DIST/$NAME.zip" "$NAME")
echo "wrote $DIST/$NAME.zip"
ls -lh "$DIST/$NAME.zip"
