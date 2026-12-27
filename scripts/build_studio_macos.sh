#!/bin/bash
# Build the independent, local Studio preview for Apple Silicon; existing apps
# and profiles are not overwritten. Use already provisioned Rust/Node tools.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd -P)"
[[ "$(uname -s)" == Darwin && "$(uname -m)" == arm64 ]] || { echo "Apple Silicon macOS required"; exit 1; }
[[ $# == 1 ]] || { echo "Usage: $0 '/path/to/LocalSR Studio.app'"; exit 1; }
out="$1"
[[ ! -e "$out" && ! -L "$out" ]] || { echo "Output already exists"; exit 1; }
export LOCALSR_STUDIO_BUILD=1 MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/desktop/src-tauri/target}"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
# Thin LTO preserves release optimization but avoids an all-at-once link on
# an 8/16 GB unified-memory Mac. An owner may override these build settings.
export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO:-thin}"
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-8}"
export TAURI_CONFIG="$(python3 - "$root/desktop/src-tauri/tauri.conf.json" <<'PY'
import json,sys
base=json.load(open(sys.argv[1]))
windows=base["app"]["windows"]
for window in windows:
    window["title"]="LocalSR Studio"
print(json.dumps({"productName":"LocalSR Studio","identifier":"com.localsr.studio.preview",
                  "app":{"windows":windows},"bundle":{"fileAssociations":[]}}))
PY
)"
(cd "$root/desktop" && npm run build)
(cd "$root/desktop/src-tauri" && cargo build --locked --offline --release --bin localsr-next --features custom-protocol)
python3 "$root/scripts/bundle_studio_macos.py" --binary "$CARGO_TARGET_DIR/release/localsr-next" --output "$out"
