#!/bin/sh
set -eu

mkdir -p "$HOME/.local/bin"
printf '%s\n' '#!/bin/sh' 'printf "%s\\n" "msb fixture 0.6.8"' >"$HOME/.local/bin/msb"
chmod 0755 "$HOME/.local/bin/msb"
