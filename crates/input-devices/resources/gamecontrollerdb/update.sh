#!/bin/sh
# Vendor SDL's community controller database (SDL_GameControllerDB) at one
# upstream commit: gamecontrollerdb.txt, as upstream has it (every
# platform's lines; the shell reads Linux's), its LICENSE (zlib), and
# UPSTREAM, which records the commit and the files' SHA-256.
#
# The package installs the database at /usr/share/mechanix/
# gamecontrollerdb.txt, which the input-devices crate reads at startup: it
# is data, updated apart from the shell, never built into it.
#
#   ./update.sh            the latest commit on master
#   ./update.sh <commit>   that commit
#
# Review the diff, then run `cargo test -p input-devices`: a test parses
# the vendored file and fails on any line it can't read.
set -eu

repo=mdqinc/SDL_GameControllerDB
here=$(dirname "$0")

commit=${1:-}
if [ -z "$commit" ]; then
    commit=$(curl -fsSL "https://api.github.com/repos/$repo/commits/master" |
        sed -n 's/^  "sha": "\([0-9a-f]\{40\}\)",$/\1/p' | head -n 1)
fi
case $commit in
    *[!0-9a-f]* | "") echo "update.sh: not a commit: '$commit'" >&2; exit 1 ;;
esac

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for file in gamecontrollerdb.txt LICENSE; do
    curl -fsSL -o "$tmp/$file" "https://raw.githubusercontent.com/$repo/$commit/$file"
done
mv "$tmp/gamecontrollerdb.txt" "$tmp/LICENSE" "$here/"

{
    echo "repository: https://github.com/$repo"
    echo "commit: $commit"
    (cd "$here" && sha256sum gamecontrollerdb.txt LICENSE)
} > "$here/UPSTREAM"
cat "$here/UPSTREAM"
