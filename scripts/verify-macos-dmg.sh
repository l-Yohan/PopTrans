#!/usr/bin/env bash
set -euo pipefail

dmg=${1:?DMG path required}
arch=${2:?Expected Mach-O architecture required}
version=${3:?Expected version required}
tmp=$(mktemp -d)
mount="$tmp/volume"
app="$tmp/PopTrans.app"

cleanup() {
  if [[ -n ${pid:-} ]]; then
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  fi
  if [[ -d "$mount" ]]; then
    hdiutil detach "$mount" || return 1
  fi
  rm -rf "$tmp"
}
trap cleanup EXIT

hdiutil verify "$dmg"
hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$dmg"
ditto "$mount/PopTrans.app" "$app"
codesign --verify --deep --strict --verbose=2 "$app"
codesign --display --verbose=2 "$app"
plist="$app/Contents/Info.plist"
[[ $(plutil -extract CFBundleShortVersionString raw "$plist") == "$version" ]]
[[ $(plutil -extract CFBundleIdentifier raw "$plist") == com.poptrans.app ]]
[[ $(plutil -extract LSUIElement raw "$plist") == true ]]
exe="$app/Contents/MacOS/PopTrans"
[[ -x "$exe" && $(lipo -archs "$exe") == "$arch" ]]
echo "Verified $version ($arch) from $dmg"

# Run native builds and Intel builds on Apple Silicon when Rosetta is available.
if [[ $(uname -m) == "$arch" ]] || /usr/bin/arch "-$arch" /usr/bin/true 2>/dev/null; then
  POPTRANS_DATA_DIR="$tmp/data" "$exe" &
  pid=$!
  sleep 8
  kill -0 "$pid"
  test ! -f "$tmp/data/tmp/startup-error.log"
  echo "Startup smoke test passed ($arch)"
else
  echo "::warning::Cannot run $arch on this host. Only static checks passed."
fi
