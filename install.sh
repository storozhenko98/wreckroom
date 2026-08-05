#!/bin/sh
set -eu

repository=storozhenko98/wreckroom
version=${WRECKROOM_VERSION:-latest}
install_dir=${WRECKROOM_INSTALL_DIR:-"${HOME:?HOME is required}/.local/bin"}
install_dependencies=${WRECKROOM_INSTALL_DEPS:-1}
assume_yes=${WRECKROOM_ASSUME_YES:-0}
modify_path=${WRECKROOM_MODIFY_PATH:-1}
msb_install_url=${WRECKROOM_MSB_INSTALL_URL:-https://install.microsandbox.dev}
original_path=${PATH:-}
installed_microsandbox=0
microsandbox_bin_dir=

fail() {
  printf 'wreckroom installer: %s\n' "$*" >&2
  exit 1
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

path_contains() {
  case ":${PATH:-}:" in
    *:"$1":*) return 0 ;;
    *) return 1 ;;
  esac
}

original_path_contains() {
  case ":$original_path:" in
    *:"$1":*) return 0 ;;
    *) return 1 ;;
  esac
}

original_command_exists() (
  IFS=:
  for directory in $original_path; do
    [ -n "$directory" ] || directory=.
    if [ -x "$directory/$1" ]; then
      return 0
    fi
  done
  return 1
)

shell_quote() {
  printf '%s' "$1" | sed "s/'/'\\\\''/g"
}

shell_profile() {
  if [ -n "${WRECKROOM_PROFILE:-}" ]; then
    printf '%s\n' "$WRECKROOM_PROFILE"
    return
  fi
  shell_name=${SHELL##*/}
  case "$shell_name" in
    zsh) printf '%s\n' "${ZDOTDIR:-$HOME}/.zshrc" ;;
    bash)
      if [ "$(uname -s)" = Darwin ]; then
        printf '%s\n' "$HOME/.bash_profile"
      else
        printf '%s\n' "$HOME/.bashrc"
      fi
      ;;
    fish) printf '%s\n' "$HOME/.config/fish/conf.d/wreckroom.fish" ;;
    *) printf '%s\n' "$HOME/.profile" ;;
  esac
}

persist_path() {
  path_dir=$1
  [ "$modify_path" = 1 ] || return 0
  original_path_contains "$path_dir" && return 0

  profile=$(shell_profile)
  profile_dir=$(dirname "$profile")
  mkdir -p "$profile_dir"
  quoted_dir=$(shell_quote "$path_dir")
  if [ "${SHELL##*/}" = fish ]; then
    path_line="fish_add_path --global --prepend '$quoted_dir' # wreckroom"
  else
    path_line="export PATH='$quoted_dir':\"\$PATH\" # wreckroom"
  fi
  if [ -f "$profile" ] && grep -Fqx "$path_line" "$profile"; then
    return 0
  fi
  printf '\n%s\n' "$path_line" >>"$profile"
  printf 'Added %s to PATH in %s\n' "$path_dir" "$profile"
}

link_into_active_path() {
  original_path_contains "$install_dir" && return 0
  if original_command_exists wreckroom; then
    return 0
  fi
  for candidate in "$HOME/bin" /opt/homebrew/bin /usr/local/bin; do
    original_path_contains "$candidate" || continue
    [ -d "$candidate" ] || continue
    [ -w "$candidate" ] || continue
    target=$candidate/wreckroom
    if [ -e "$target" ] && [ ! -L "$target" ]; then
      continue
    fi
    if [ -L "$target" ]; then
      linked_target=$(readlink "$target" 2>/dev/null || true)
      [ "$linked_target" = "$install_dir/wreckroom" ] || continue
    fi
    ln -sf "$install_dir/wreckroom" "$target"
    printf 'Linked %s so wreckroom is available in this terminal\n' "$target"
    return 0
  done
  return 1
}

confirm_dependency_install() {
  if [ "$assume_yes" = 1 ]; then
    return 0
  fi
  if [ ! -r /dev/tty ]; then
    return 1
  fi
  printf 'Microsandbox is required. Install it with its official macOS/Linux installer now? [Y/n] ' >/dev/tty
  IFS= read -r answer </dev/tty || return 1
  case "$answer" in
    ''|y|Y|yes|YES|Yes) return 0 ;;
    *) return 1 ;;
  esac
}

ensure_microsandbox() {
  msb_command=${WRECKROOM_MSB:-msb}
  if command -v "$msb_command" >/dev/null 2>&1; then
    return 0
  fi
  if [ "$msb_command" = msb ] && [ -x "$HOME/.local/bin/msb" ]; then
    PATH="$HOME/.local/bin:${PATH:-}"
    export PATH
    microsandbox_bin_dir=$HOME/.local/bin
    return 0
  fi
  if [ "$install_dependencies" = 0 ]; then
    printf 'Skipping Microsandbox dependency check (WRECKROOM_INSTALL_DEPS=0).\n' >&2
    return 0
  fi
  if [ -n "${WRECKROOM_MSB:-}" ]; then
    fail "WRECKROOM_MSB points to a missing executable: $WRECKROOM_MSB"
  fi
  confirm_dependency_install || fail "Microsandbox installation declined. Run: curl -fsSL $msb_install_url | sh"

  msb_installer=$temporary_dir/microsandbox-install.sh
  printf 'Downloading the official Microsandbox installer...\n'
  download "$msb_install_url" "$msb_installer"
  sh "$msb_installer"
  PATH="$HOME/.local/bin:${PATH:-}"
  export PATH
  command -v msb >/dev/null 2>&1 || fail "Microsandbox was installed, but msb was not found at $HOME/.local/bin/msb"
  installed_microsandbox=1
  microsandbox_bin_dir=$HOME/.local/bin
}

case "$(uname -s):$(uname -m)" in
  Darwin:arm64) archive=wreckroom-macos-aarch64.tar.gz ;;
  Linux:x86_64|Linux:amd64) archive=wreckroom-linux-x86_64.tar.gz ;;
  Linux:aarch64|Linux:arm64) archive=wreckroom-linux-aarch64.tar.gz ;;
  *) fail "unsupported platform: $(uname -s)/$(uname -m)" ;;
esac

temporary_base=${TMPDIR:-/tmp}
temporary_dir=$(mktemp -d "$temporary_base/wreckroom-install.XXXXXX")
cleanup() {
  case "$temporary_dir" in
    "$temporary_base"/wreckroom-install.*) rm -rf -- "$temporary_dir" ;;
    *) printf 'wreckroom installer: refusing unsafe cleanup path: %s\n' "$temporary_dir" >&2 ;;
  esac
}
trap cleanup EXIT HUP INT TERM

ensure_microsandbox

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
if [ -n "$microsandbox_bin_dir" ]; then
  persist_path "$microsandbox_bin_dir"
fi
persist_path "$install_dir"

if original_path_contains "$install_dir" || link_into_active_path; then
  printf 'Ready: run wreckroom doctor\n'
else
  quoted_install_dir=$(shell_quote "$install_dir")
  if [ "$modify_path" = 1 ]; then
    printf 'PATH is saved for new shells. To use Wreckroom in this terminal, run:\n'
  else
    printf 'To use Wreckroom in this terminal, run:\n'
  fi
  printf '  export PATH='"'"'%s'"'"':"$PATH"\n' "$quoted_install_dir"
  printf 'Then run: wreckroom doctor\n'
fi

if [ "$installed_microsandbox" = 1 ]; then
  printf 'Installed Microsandbox with its official cross-platform installer.\n'
fi
if [ "$(uname -s)" = Linux ] && [ ! -e /dev/kvm ]; then
  printf 'Warning: /dev/kvm is missing; Wreckroom needs KVM enabled to run on Linux.\n' >&2
fi
