#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export PATH="$HOME/.local/bin:$HOME/.local/share/fnm:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

if ! command -v node >/dev/null 2>&1; then
  if command -v fnm >/dev/null 2>&1; then
    eval "$(fnm env)"
  elif [ -s "$HOME/.nvm/nvm.sh" ]; then
    # shellcheck disable=SC1090
    . "$HOME/.nvm/nvm.sh"
  fi
fi

if ! command -v node >/dev/null 2>&1; then
  echo "dev-ui.sh: node not found in PATH" >&2
  exit 1
fi

REBUILD=0
UI_ARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    --rebuild)
      REBUILD=1
      shift
      ;;
    *)
      UI_ARGS+=("$1")
      shift
      ;;
  esac
done

if [ ! -f "$ROOT/ui/node_modules/morphdom/package.json" ] || [ ! -f "$ROOT/ui/node_modules/esbuild/package.json" ]; then
  echo "[dev-ui] Installing frontend dependencies (npm ci)..."
  (cd "$ROOT/ui" && npm ci)
fi

if [ "$REBUILD" -eq 1 ]; then
  echo "[dev-ui] Building UI & Rust release binary..."
  (cd "$ROOT/ui" && node build.mjs)
  (cd "$ROOT" && cargo build --release)
  mkdir -p "$HOME/.local/bin"
  cp "$ROOT/target/release/devreaper" "$HOME/.local/bin/.devreaper.tmp.$$"
  chmod 755 "$HOME/.local/bin/.devreaper.tmp.$$"
  mv -f "$HOME/.local/bin/.devreaper.tmp.$$" "$HOME/.local/bin/devreaper"
fi

if [ -x "$HOME/.local/bin/devreaper" ]; then
  BIN="$HOME/.local/bin/devreaper"
elif [ -x "$ROOT/target/release/devreaper" ]; then
  BIN="$ROOT/target/release/devreaper"
elif [ -x "$ROOT/target/debug/devreaper" ]; then
  BIN="$ROOT/target/debug/devreaper"
else
  echo "[dev-ui] Binary not found; building release binary once..."
  (cd "$ROOT/ui" && node build.mjs)
  (cd "$ROOT" && cargo build --release)
  BIN="$ROOT/target/release/devreaper"
fi

WATCH_PID=""
cleanup() {
  if [ -n "$WATCH_PID" ] && kill -0 "$WATCH_PID" 2>/dev/null; then
    kill "$WATCH_PID" 2>/dev/null || true
    wait "$WATCH_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT INT TERM

(cd "$ROOT/ui" && node build.mjs --watch) &
WATCH_PID=$!

# Wait briefly for initial build to land
for _ in $(seq 1 40); do
  [ -f "$ROOT/src/mcp/monitor.html" ] && break
  sleep 0.05
done

echo "[dev-ui] Hot reload active: edit ui/src/* and the browser refreshes automatically."
if [ ${#UI_ARGS[@]} -gt 0 ]; then
  DEVREAPER_APP_HTML="$ROOT/src/mcp/monitor.html" "$BIN" ui "${UI_ARGS[@]}"
else
  DEVREAPER_APP_HTML="$ROOT/src/mcp/monitor.html" "$BIN" ui
fi
