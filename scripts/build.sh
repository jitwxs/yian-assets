#!/usr/bin/env bash
# Yian Assets：编译、启动、测试、打包的一键脚本。
#
#   ./scripts/build.sh          编译并启动（debug，默认）
#   ./scripts/build.sh run      同上
#   ./scripts/build.sh release  编译并启动 release 版本
#   ./scripts/build.sh build [--target <Rust target|all>]  构建并打包到 dist/
#   ./scripts/build.sh test     运行全部测试
#   ./scripts/build.sh check    格式、clippy 和测试，提交前跑一遍
#   ./scripts/build.sh clean    清理 target/ 和 dist/
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

BIN=yian-assets
APP_NAME='Yian Assets'
DIST=dist
TARGET_DIR=${CARGO_TARGET_DIR:-target}

case "$(uname -s)" in
  Darwin) OS=macos ;;
  Linux) OS=linux ;;
  MINGW* | MSYS* | CYGWIN*) OS=windows ;;
  *) OS=$(uname -s | tr '[:upper:]' '[:lower:]') ;;
esac
ARCH=$(uname -m)

log() { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
die() { printf '\033[1;31m错误：\033[0m %s\n' "$*" >&2; exit 1; }

require() {
  command -v "$1" > /dev/null 2>&1 || die "找不到 $1，请先安装（https://rustup.rs）"
}

# 从 [workspace.package] 读版本号。
version() {
  sed -n '/^\[workspace\.package\]/,/^\[/{s/^version *= *"\(.*\)"/\1/p;}' Cargo.toml | head -n 1
}

usage() {
  sed -n '2,10p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

make_macos_app() {
  local app=$1 binary=$2 ver=$3
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  sed "s/@VERSION@/$ver/g" assets/branding/macos-info.plist > "$app/Contents/Info.plist"
  cp assets/branding/yian.icns "$app/Contents/Resources/"
  cp -p "$binary" "$app/Contents/MacOS/$BIN"
  # An arm64 executable needs a valid signature after the bundle is assembled.
  codesign --force --sign - "$app"
}

run_macos() {
  local profile=$1 ver
  shift
  ver=$(version)
  [[ -n $ver ]] || die "读不到 Cargo.toml 里的版本号"
  local app="$TARGET_DIR/$profile/$APP_NAME.app"
  make_macos_app "$app" "$TARGET_DIR/$profile/$BIN" "$ver"
  exec "$app/Contents/MacOS/$BIN" "$@"
}

cmd_run() {
  log "编译并启动（debug）"
  if [[ $OS == macos ]]; then
    cargo build --bin "$BIN"
    run_macos debug "$@"
  else
    cargo run --bin "$BIN" -- "$@"
  fi
}

cmd_release() {
  log "编译并启动（release）"
  if [[ $OS == macos ]]; then
    cargo build --release --bin "$BIN"
    run_macos release "$@"
  else
    cargo run --release --bin "$BIN" -- "$@"
  fi
}

cmd_build() {
  local ver name dir target target_os target_arch binary_dir entry
  target=""
  if [[ $# -gt 0 ]]; then
    [[ $# == 2 && $1 == --target && -n $2 ]] || die '用法：build [--target <Rust target|all>]'
    target=$2
  fi
  if [[ $target == all ]]; then
    [[ $OS == macos ]] || die 'all 需要在 macOS 上执行，以便构建和签名 macOS 应用'
    require rustup
    local mac_target missing installed item
    case "$ARCH" in
      arm64|aarch64) mac_target=aarch64-apple-darwin ;;
      x86_64) mac_target=x86_64-apple-darwin ;;
      *) die "不支持的 macOS 架构：$ARCH" ;;
    esac
    local targets=("$mac_target" x86_64-pc-windows-gnu x86_64-unknown-linux-gnu)
    installed=$(rustup target list --installed)
    missing=''
    for item in "${targets[@]}"; do
      if ! grep -Fxq "$item" <<< "$installed"; then
        missing="$missing $item"
      fi
    done
    if [[ -n $missing ]]; then
      die "缺少 Rust 目标：${missing}。请运行 rustup target add${missing}，并配置对应的交叉编译器、链接器和目标系统依赖。"
    fi
    log '构建 macOS（当前架构）、Windows x86_64 和 Linux x86_64'
    for item in "${targets[@]}"; do
      cmd_build --target "$item"
    done
    return
  fi
  target_os=$OS
  target_arch=$ARCH
  binary_dir="$TARGET_DIR/release"
  if [[ -n $target ]]; then
    case "$target" in
      aarch64-apple-darwin|x86_64-apple-darwin) target_os=macos ;;
      x86_64-pc-windows-gnu|x86_64-pc-windows-msvc|aarch64-pc-windows-msvc) target_os=windows ;;
      x86_64-unknown-linux-gnu|aarch64-unknown-linux-gnu) target_os=linux ;;
      *) die "不支持的目标：$target" ;;
    esac
    target_arch=${target%%-*}
    [[ $target_arch == aarch64 && $target_os == macos ]] && target_arch=arm64
    binary_dir="$TARGET_DIR/$target/release"
  fi
  [[ $target_os != macos || $OS == macos ]] || die 'macOS 应用打包需要在 macOS 上运行 codesign'
  ver=$(version)
  [[ -n $ver ]] || die "读不到 Cargo.toml 里的版本号"
  name="$BIN-$ver-$target_os-$target_arch"
  [[ -z $target ]] || name="$BIN-$ver-$target"
  dir="$DIST/$name"

  log "构建 $name"
  if [[ -n $target ]]; then
    cargo build --release --locked --bin "$BIN" --target "$target"
  else
    cargo build --release --locked --bin "$BIN"
  fi

  rm -rf "$dir" "$DIST/$name.tar.gz" "$DIST/$name.zip"
  mkdir -p "$dir"
  entry="$BIN"
  [[ $target_os == windows ]] && entry="$BIN.exe"
  if [[ $target_os == macos ]]; then
    entry="$APP_NAME.app"
    make_macos_app "$dir/$entry" "$binary_dir/$BIN" "$ver"
  else
    cp "$binary_dir/$entry" "$dir/"
  fi
  [[ -f README.md ]] && cp README.md "$dir/"

  log "打包"
  if [[ $target_os == windows ]] && command -v zip > /dev/null 2>&1; then
    (cd "$DIST" && zip -qr "$name.zip" "$name")
    log "完成：$DIST/$name.zip"
  else
    tar -C "$DIST" -czf "$DIST/$name.tar.gz" "$name"
    log "完成：$DIST/$name.tar.gz"
  fi
  log "启动入口：$dir/$entry"
}

cmd_test() {
  log "运行测试"
  cargo test --workspace --locked "$@"
}

cmd_check() {
  log "检查格式"
  cargo fmt --all --check
  log "clippy"
  cargo clippy --workspace --all-targets --locked -- -D warnings
  cmd_test
}

cmd_clean() {
  log "清理"
  cargo clean
  rm -rf "$DIST"
}

require cargo

command=${1:-run}
[[ $# -gt 0 ]] && shift

case "$command" in
  run) cmd_run "$@" ;;
  release) cmd_release "$@" ;;
  build) cmd_build "$@" ;;
  test) cmd_test "$@" ;;
  check) cmd_check ;;
  clean) cmd_clean ;;
  help | -h | --help) usage ;;
  *) usage >&2; die "未知命令「${command}」" ;;
esac
