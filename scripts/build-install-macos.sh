#!/usr/bin/env bash
set -euo pipefail

# Build the current checkout for this Mac. Only --install replaces the installed app.
if [[ $(uname -s) != Darwin ]]; then
  echo '此脚本仅适用于 macOS，不会构建或修改 Windows 版本。' >&2
  exit 1
fi
if [[ $# -gt 1 || ( $# -eq 1 && $1 != --install ) ]]; then
  echo '用法: bash scripts/build-install-macos.sh [--install]' >&2
  exit 1
fi

if [[ -r "$HOME/.cargo/env" ]]; then
  source "$HOME/.cargo/env"
fi
if ! command -v cargo >/dev/null || ! command -v rustc >/dev/null; then
  echo '缺少 Rust/Cargo。请先在终端安装 Rust stable: https://rustup.rs/，再重试。' >&2
  exit 1
fi
if ! command -v node >/dev/null || ! command -v npx >/dev/null; then
  echo '缺少 Node.js/npm，请先安装 Node.js LTS。' >&2
  exit 1
fi
xcode-select -p >/dev/null

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
version=$(node -p "require('./package.json').version")
cpu=$(uname -m)
case "$cpu" in
  arm64) target=aarch64-apple-darwin; label=aarch64 ;;
  x86_64) target=x86_64-apple-darwin; label=x64 ;;
  *) echo "不支持的 Mac 架构: $cpu" >&2; exit 1 ;;
esac

echo "[1/3] 构建当前本地源码: PopTrans v$version ($target)"
npx --yes @tauri-apps/cli@2.13.1 build --target "$target" --config src-tauri/tauri.macos.conf.json

bundle="$root/src-tauri/target/$target/release/bundle"
app="$bundle/macos/PopTrans.app"
plist="$app/Contents/Info.plist"
dist="$root/dist/local-macos"
mkdir -p "$dist"

echo '[2/3] 校验本地构建产物'
codesign --verify --deep --strict --verbose=2 "$app"
[[ $(plutil -extract CFBundleShortVersionString raw "$plist") == "$version" ]]
[[ $(plutil -extract CFBundleIdentifier raw "$plist") == com.poptrans.app ]]
[[ $(plutil -extract LSUIElement raw "$plist") == true ]]
[[ $(lipo -archs "$app/Contents/MacOS/PopTrans") == "$cpu" ]]
dmg_files=("$bundle/dmg/"*"$version"*.dmg)
if [[ ${#dmg_files[@]} -ne 1 || ! -f "${dmg_files[0]}" ]]; then
  echo '没有找到唯一的当前版本 DMG，请检查构建产物目录。' >&2
  exit 1
fi
hdiutil verify "${dmg_files[0]}"
dmg="$dist/PopTrans-v$version-macos-$label-local.dmg"
cp "${dmg_files[0]}" "$dmg"
shasum -a 256 "$dmg"
echo "本地 DMG: $dmg"

if [[ ${1:-} != --install ]]; then
  echo '仅构建完成；如需替换已安装应用，请使用 --install。'
  exit 0
fi

echo '[3/3] 安装本地应用（保留旧版备份及用户数据）'
if pgrep -x PopTrans >/dev/null; then
  echo '请先通过顶部菜单栏退出正在运行的 PopTrans，避免替换运行中的应用。'
  read -r -p '退出后按回车继续：' _
  if pgrep -x PopTrans >/dev/null; then
    echo 'PopTrans 仍在运行，未替换应用。' >&2
    exit 1
  fi
fi

install_dir=/Applications
destination="$install_dir/PopTrans.app"
if [[ ! -w "$install_dir" ]]; then
  echo "无应用程序目录写权限，请手动打开本地 DMG 安装: $dmg" >&2
  exit 1
fi

# Stage and verify the replacement before moving the currently installed app.
stage=$(mktemp -d "$install_dir/.PopTrans-install.XXXXXX")
trap 'rm -rf "$stage"' EXIT
ditto "$app" "$stage/PopTrans.app"
codesign --verify --deep --strict --verbose=2 "$stage/PopTrans.app"

backup=''
if [[ -e "$destination" || -L "$destination" ]]; then
  backup_dir=$(mktemp -d "$dist/backup-XXXXXX")
  backup="$backup_dir/PopTrans.app"
  mv "$destination" "$backup"
  echo "旧版已备份: $backup"
fi
if ! mv "$stage/PopTrans.app" "$destination"; then
  if [[ -n "$backup" && ! -e "$destination" ]]; then
    mv "$backup" "$destination" || echo "恢复失败，请从备份恢复: $backup" >&2
  fi
  echo '本地应用替换失败。' >&2
  exit 1
fi

echo "安装成功: $destination"
echo '原有下载文件、~/Library/Application Support/PopTrans 中的配置与历史均未删除。'
open "$destination"
