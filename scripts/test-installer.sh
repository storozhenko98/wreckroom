#!/bin/sh
set -eu

project_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
temporary_base=${TMPDIR:-/tmp}
test_root=$(mktemp -d "$temporary_base/wreckroom-installer-tests.XXXXXX")

cleanup() {
  case "$test_root" in
    "$temporary_base"/wreckroom-installer-tests.*) rm -rf -- "$test_root" ;;
    *) printf 'refusing unsafe cleanup path: %s\n' "$test_root" >&2 ;;
  esac
}
trap cleanup EXIT HUP INT TERM

mkdir -p "$test_root/bin" "$test_root/release" "$test_root/package"
cp "$project_root/tests/installer/fake-curl" "$test_root/bin/curl"
cp "$project_root/tests/installer/fake-uname" "$test_root/bin/uname"
chmod 0755 "$test_root/bin/curl" "$test_root/bin/uname"
printf '%s\n' '#!/bin/sh' 'printf "%s\\n" "wreckroom fixture"' >"$test_root/package/wreckroom"
chmod 0755 "$test_root/package/wreckroom"

for archive in \
  wreckroom-macos-aarch64.tar.gz \
  wreckroom-linux-x86_64.tar.gz \
  wreckroom-linux-aarch64.tar.gz
do
  LC_ALL=C tar -C "$test_root/package" -czf "$test_root/release/$archive" wreckroom
done
if command -v sha256sum >/dev/null 2>&1; then
  (cd "$test_root/release" && sha256sum wreckroom-*.tar.gz >SHA256SUMS)
else
  (cd "$test_root/release" && shasum -a 256 wreckroom-*.tar.gz >SHA256SUMS)
fi

run_case() {
  name=$1
  os=$2
  arch=$3
  shell=$4
  expected_archive=$5
  expected_profile=$6
  case_root=$test_root/$name
  case_home=$case_root/home
  mkdir -p "$case_home/bin" "$case_root/tmp"

  HOME="$case_home" \
    SHELL="$shell" \
    PATH="$test_root/bin:$case_home/bin:/usr/bin:/bin:/usr/sbin:/sbin" \
    TMPDIR="$case_root/tmp" \
    WRECKROOM_ASSUME_YES=1 \
    WRECKROOM_VERSION=v-test \
    INSTALLER_TEST_OS="$os" \
    INSTALLER_TEST_ARCH="$arch" \
    INSTALLER_TEST_LOG="$case_root/downloads.log" \
    INSTALLER_TEST_FIXTURES="$project_root/tests/installer" \
    INSTALLER_TEST_RELEASE="$test_root/release" \
    sh "$project_root/install.sh" >"$case_root/install.out" 2>"$case_root/install.err"

  HOME="$case_home" \
    SHELL="$shell" \
    PATH="$test_root/bin:$case_home/bin:/usr/bin:/bin:/usr/sbin:/sbin" \
    TMPDIR="$case_root/tmp" \
    WRECKROOM_ASSUME_YES=1 \
    WRECKROOM_VERSION=v-test \
    INSTALLER_TEST_OS="$os" \
    INSTALLER_TEST_ARCH="$arch" \
    INSTALLER_TEST_LOG="$case_root/downloads.log" \
    INSTALLER_TEST_FIXTURES="$project_root/tests/installer" \
    INSTALLER_TEST_RELEASE="$test_root/release" \
    sh "$project_root/install.sh" >"$case_root/reinstall.out" 2>"$case_root/reinstall.err"

  test -x "$case_home/.local/bin/wreckroom"
  test -x "$case_home/.local/bin/msb"
  test -L "$case_home/bin/wreckroom"
  test "$(grep -Fc '# wreckroom' "$case_home/$expected_profile")" -eq 1
  grep -Fq 'https://install.microsandbox.dev' "$case_root/downloads.log"
  grep -Fq "/$expected_archive" "$case_root/downloads.log"
  grep -Fq 'official cross-platform installer' "$case_root/install.out"
  grep -Fq 'Ready: run wreckroom doctor' "$case_root/install.out"
  grep -Fq 'Ready: run wreckroom doctor' "$case_root/reinstall.out"
  PATH="$case_home/bin:/usr/bin:/bin" wreckroom --version >/dev/null
}

run_case macos Darwin arm64 /bin/zsh wreckroom-macos-aarch64.tar.gz .zshrc
run_case linux-x86 Linux x86_64 /bin/bash wreckroom-linux-x86_64.tar.gz .bashrc
run_case linux-arm Linux aarch64 /bin/bash wreckroom-linux-aarch64.tar.gz .bashrc

printf 'Wreckroom installer checks passed for macOS arm64 and Linux x86_64/arm64.\n'
