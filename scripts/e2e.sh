#!/bin/sh
set -eu

project_root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
temporary_base=${TMPDIR:-/tmp}
e2e_root=$(mktemp -d "$temporary_base/wreckroom-e2e.XXXXXX")

cleanup() {
  case "$e2e_root" in
    "$temporary_base"/wreckroom-e2e.*) rm -rf -- "$e2e_root" ;;
    *) printf 'refusing unsafe cleanup path: %s\n' "$e2e_root" >&2 ;;
  esac
}
trap cleanup EXIT HUP INT TERM

cargo build --manifest-path "$project_root/Cargo.toml"
wreckroom_bin="$project_root/target/debug/wreckroom"

cp -R "$project_root/tests/fixtures/workspace" "$e2e_root/source"
(
  cd "$e2e_root/source"
  WRECKROOM_HOME="$e2e_root/wreckroom-home" "$wreckroom_bin" run -- \
    /bin/sh -ec 'printf "changed\n" > keep.txt; rm delete.txt; mkdir generated; printf "new\n" > generated/new.txt'
)

test "$(sed -n '1p' "$e2e_root/source/keep.txt")" = original
test -f "$e2e_root/source/delete.txt"
test ! -e "$e2e_root/source/generated"

(
  cd "$e2e_root/source"
  WRECKROOM_HOME="$e2e_root/wreckroom-home" "$wreckroom_bin" apply
)

test "$(sed -n '1p' "$e2e_root/source/keep.txt")" = changed
test ! -e "$e2e_root/source/delete.txt"
test "$(sed -n '1p' "$e2e_root/source/generated/new.txt")" = new

(
  cd "$e2e_root/source"
  WRECKROOM_HOME="$e2e_root/wreckroom-home" "$wreckroom_bin" discard
)

cp -R "$project_root/tests/fixtures/parent" "$e2e_root/parent"
(
  cd "$e2e_root/parent/app"
  WRECKROOM_HOME="$e2e_root/inherit-home" "$wreckroom_bin" --inherit run -- \
    /bin/sh -ec 'if printf "bad\n" > ../shared/reference.txt; then exit 9; fi; cp ../shared/reference.txt copied.txt'
)

test "$(sed -n '1p' "$e2e_root/parent/shared/reference.txt")" = "readable from inherited parent"
test ! -e "$e2e_root/parent/app/copied.txt"

(
  cd "$e2e_root/parent/app"
  WRECKROOM_HOME="$e2e_root/inherit-home" "$wreckroom_bin" apply
  WRECKROOM_HOME="$e2e_root/inherit-home" "$wreckroom_bin" discard
)

test "$(sed -n '1p' "$e2e_root/parent/app/copied.txt")" = "readable from inherited parent"
test "$(sed -n '1p' "$e2e_root/parent/shared/reference.txt")" = "readable from inherited parent"

printf 'Wreckroom end-to-end checks passed.\n'
