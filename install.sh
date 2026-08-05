#!/bin/sh
set -eu

repository=storozhenko98/wreckroom
version=${WRECKROOM_VERSION:-latest}
install_dir=${WRECKROOM_INSTALL_DIR:-"${HOME:?HOME is required}/.local/bin"}
install_dependencies=${WRECKROOM_INSTALL_DEPS:-1}
assume_yes=${WRECKROOM_ASSUME_YES:-0}

fail() {
  printf 'wreckroom installer: %s\n' "$*" >&2
  exit 1
}

find_brew() {
  if command -v brew >/dev/null 2>&1; then
    command -v brew
  elif [ -x /opt/homebrew/bin/brew ]; then
    printf '%s\n' /opt/homebrew/bin/brew
  elif [ -x /home/linuxbrew/.linuxbrew/bin/brew ]; then
    printf '%s\n' /home/linuxbrew/.linuxbrew/bin/brew
  else
    return 1
  fi
}

confirm_dependency_install() {
  if [ "$assume_yes" = 1 ]; then
    return 0
  fi
  if [ ! -r /dev/tty ]; then
    return 1
  fi
  printf 'Microsandbox is required. Install it with Homebrew now? [Y/n] ' >/dev/tty
  IFS= read -r answer </dev/tty || return 1
  case "$answer" in
    ''|y|Y|yes|YES|Yes) return 0 ;;
    *) return 1 ;;
  esac
}

ensure_microsandbox() {
  if command -v "${WRECKROOM_MSB:-msb}" >/dev/null 2>&1; then
    return 0
  fi
  if [ "$install_dependencies" = 0 ]; then
    printf 'Skipping Microsandbox dependency check (WRECKROOM_INSTALL_DEPS=0).\n' >&2
    return 0
  fi
  brew_bin=$(find_brew) || fail "Microsandbox is required and Homebrew was not found. Install Homebrew from https://brew.sh, then run: brew install superradcompany/tap/microsandbox"
  confirm_dependency_install || fail "Microsandbox installation declined. Run: brew install superradcompany/tap/microsandbox"
  "$brew_bin" install superradcompany/tap/microsandbox
  command -v "${WRECKROOM_MSB:-msb}" >/dev/null 2>&1 || fail "Microsandbox was installed, but msb is not on PATH"
}

download() {
  source_url=$1
  destination=$2
  if command -v curl >/dev/null 2>&1; then
    curl --proto '=https' --tlsv1.2 -fsSL "$source_url" -o "$destination"
  elif command -v wget >/dev/null 2>&1; then
    wget --https-only --quiet "$source_url" -O "$destination"
  else
    fail "curl or wget is required"
  fi
}

case "$(uname -s):$(uname -m)" in
  Darwin:arm64) archive=wreckroom-macos-aarch64.tar.gz ;;
  Linux:x86_64|Linux:amd64) archive=wreckroom-linux-x86_64.tar.gz ;;
  Linux:aarch64|Linux:arm64) archive=wreckroom-linux-aarch64.tar.gz ;;
  *) fail "unsupported platform: $(uname -s)/$(uname -m)" ;;
esac

ensure_microsandbox

temporary_base=${TMPDIR:-/tmp}
temporary_dir=$(mktemp -d "$temporary_base/wreckroom-install.XXXXXX")
cleanup() {
  case "$temporary_dir" in
    "$temporary_base"/wreckroom-install.*) rm -rf -- "$temporary_dir" ;;
    *) printf 'wreckroom installer: refusing unsafe cleanup path: %s\n' "$temporary_dir" >&2 ;;
  esac
}
trap cleanup EXIT HUP INT TERM

if [ "$version" = latest ]; then
  release_base="https://github.com/$repository/releases/latest/download"
else
  release_base="https://github.com/$repository/releases/download/$version"
fi

download "$release_base/$archive" "$temporary_dir/$archive"
download "$release_base/SHA256SUMS" "$temporary_dir/SHA256SUMS"

expected=$(LC_ALL=C awk -v archive="$archive" '$2 == archive || $2 == "*" archive { print $1; exit }' "$temporary_dir/SHA256SUMS")
[ -n "$expected" ] || fail "SHA256SUMS does not contain $archive"
if command -v sha256sum >/dev/null 2>&1; then
  actual=$(sha256sum "$temporary_dir/$archive" | LC_ALL=C awk '{ print $1 }')
elif command -v shasum >/dev/null 2>&1; then
  actual=$(shasum -a 256 "$temporary_dir/$archive" | LC_ALL=C awk '{ print $1 }')
else
  fail "sha256sum or shasum is required"
fi
[ "$actual" = "$expected" ] || fail "checksum mismatch for $archive"

LC_ALL=C tar -xzf "$temporary_dir/$archive" -C "$temporary_dir"
[ -f "$temporary_dir/wreckroom" ] || fail "archive does not contain wreckroom"
mkdir -p "$install_dir"
install -m 0755 "$temporary_dir/wreckroom" "$install_dir/wreckroom"

printf 'Installed Wreckroom to %s/wreckroom\n' "$install_dir"
case ":${PATH:-}:" in
  *:"$install_dir":*) ;;
  *) printf 'Add %s to PATH, then run: wreckroom doctor\n' "$install_dir" ;;
esac
