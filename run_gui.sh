#!/usr/bin/env bash

# Support the documented invocation with either sh or bash.
[ -n "${BASH_VERSION:-}" ] || exec bash "$0" "$@"
set -euo pipefail

RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
BLUE='\033[0;34m'
NC='\033[0m'

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
APP_DIR="$SCRIPT_DIR/apps/vesta-gui"

NO_WATCH=false
if [ "${1:-}" = "--no-watch" ]; then
    NO_WATCH=true
    shift
fi

if [ ! -d "$APP_DIR" ]; then
    echo -e "${RED}❌ Error: apps/vesta-gui directory not found in $SCRIPT_DIR${NC}"
    exit 1
fi

cd "$APP_DIR"

echo -e "${BLUE}🚀 Starting Vesta...${NC}"
echo ""

# 1. Prerequisite Checks
if ! command -v npm &> /dev/null; then
    echo -e "${RED}❌ Error: npm not found. Install Node.js to continue.${NC}"
    exit 1
fi

if [ ! -d "node_modules" ]; then
    echo -e "${YELLOW}📦 Installing frontend dependencies...${NC}"
    npm ci
    echo ""
fi

if [ ! -f "node_modules/.bin/tauri" ]; then
    echo -e "${YELLOW}📦 Installing local Tauri CLI...${NC}"
    npm ci
    echo ""
fi

echo -e "${GREEN}✅ Dependencies OK${NC}"

export WEBKIT_DISABLE_COMPOSITING_MODE=1
export WHISPER_DONT_GENERATE_BINDINGS=1

if [ "$NO_WATCH" = true ]; then
    echo -e "${BLUE}📦 Building the frontend once (no file watchers or Vite server)...${NC}"
    npm run build
    exec npx tauri dev --no-watch --no-dev-server --config '{"build":{"beforeDevCommand":null,"devUrl":null}}' "$@"
fi

# 2. Dynamic Port Selection
BASE_PORT=5175
PORT=$BASE_PORT

port_in_use() {
    ss -tln 2>/dev/null | awk '{print $4}' | grep -q ":${1}$"
}

find_free_port() {
    local port=$1
    while port_in_use "$port"; do
        port=$((port + 1))
    done
    echo "$port"
}

PORT=$(find_free_port "$BASE_PORT")
export PORT
echo -e "${GREEN}🔌 Using available port $PORT${NC}"

echo -e "${BLUE}🖥️  Starting Tauri in dev mode on port $PORT...${NC}"
echo -e "${YELLOW}   (Press Ctrl+C to stop)${NC}"
echo ""

npx tauri dev --config "{\"build\": {\"devUrl\": \"http://localhost:$PORT\"}}" "$@"
