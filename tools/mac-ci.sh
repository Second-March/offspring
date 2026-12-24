#!/usr/bin/env bash
# Run the macOS checks on a Mac of our own and report them on the commit.
#
#   bash tools/mac-ci.sh             check HEAD
#   bash tools/mac-ci.sh <commit>    check another commit
#       ... <commit> --reviewed      even if it came from a fork
#   bash tools/mac-ci.sh --on-push   from now on, check whatever this clone pushes
#
# One-time setup: an SSH host (key login) that has Rust installed.
#   git config offspring.mac <host>
#   git config offspring.macdir <folder on it>     default: offspring-checks
#
# Why not a self-hosted GitHub runner: this repo is public, and `check.yml`
# runs on every pull request, so anyone could open one and run their code on
# that Mac. Here the Mac waits for nobody. We send it a commit, from a
# machine that is already trusted to log in to it.
set -uo pipefail

cd "$(git rev-parse --show-toplevel)" || exit 1
context="Rust (macOS)"
die() { echo "mac-ci: $*" >&2; exit 1; }

if [ "${1-}" = "--on-push" ]; then
    hook="$(git rev-parse --git-common-dir)/hooks/pre-push"
    [ -e "$hook" ] && ! grep -q mac-ci.sh "$hook" && die "there is another pre-push hook already: $hook"
    cat > "$hook" <<'HOOK'
#!/bin/sh
# Installed by tools/mac-ci.sh --on-push. Delete this file to stop.
# Checks run in the background, so a push never waits for them.
[ "$1" = origin ] || exit 0
script="$(git rev-parse --show-toplevel)/tools/mac-ci.sh"
[ -f "$script" ] || exit 0
log="$(cd "$(git rev-parse --git-common-dir)" && pwd)/mac-ci.log"
while read -r _ sha ref _; do
    case "$sha" in *[!0]*) ;; *) continue ;; esac
    case "$ref" in
        refs/heads/*) nohup bash "$script" "$sha" > "$log" 2>&1 < /dev/null & ;;
    esac
done
exit 0
HOOK
    chmod +x "$hook"
    echo "Every push to origin is now checked on the Mac. To stop, delete $hook"
    exit 0
fi

host="$(git config offspring.mac)" || die "no Mac set up. Run: git config offspring.mac <ssh host>"
dir="$(git config offspring.macdir || echo offspring-checks)"
sha="$(git rev-parse --verify --quiet "${1:-HEAD}^{commit}")" || die "no such commit: ${1-}"

# Someone else's code doesn't get to run on the Mac just because their pull
# request was checked out here: refuse anything holding a commit that only
# exists in a pull request from a fork. (GitHub's own "pull requests of this
# commit" lookup leaves those out.) Not being able to tell also stops it.
if [ "${2-}" != --reviewed ]; then
    forks="$(gh pr list --state all --limit 1000 --json number,isCrossRepository \
        -q '.[] | select(.isCrossRepository) | .number')" || die "couldn't ask GitHub about pull requests"
    ours="$(git rev-list "$sha" --not --remotes=origin)"
    if [ -n "$forks" ] && [ -n "$ours" ]; then
        # shellcheck disable=SC2046  # one refspec per pull request
        git fetch --quiet --force origin $(sed -E 's#.*#refs/pull/&/head:refs/mac-ci/&#' <<< "$forks") ||
            die "couldn't fetch the pull requests from forks"
        theirs="$(git rev-list --glob='refs/mac-ci/*' --not --remotes=origin | grep -m1 -xF "$ours")"
        if [ -n "$theirs" ]; then
            pr="$(git for-each-ref --contains "$theirs" --format='%(refname:lstrip=2)' refs/mac-ci | head -1)"
            die "this has code from a fork (pull request $pr). Read it first, then add --reviewed"
        fi
    fi
fi

report() { # state, description
    gh api "repos/{owner}/{repo}/statuses/$sha" -f state="$1" -f context="$context" \
        -f description="$2" --silent 2> /dev/null
}

# Runs on the Mac, with the commit as a tar file on stdin.
remote='
set -e -o pipefail
mkdir -p "$1"; cd "$1"
# One run at a time; a lock this old is from a run that died.
until mkdir lock 2> /dev/null; do
    if [ -n "$(find lock -maxdepth 0 -mmin +30 2> /dev/null)" ]; then rmdir lock; else sleep 3; fi
done
trap "rmdir \"$PWD/lock\"" EXIT
rm -rf src; mkdir -p src/build
# -m: files dated now. With the date of the commit, Cargo would take an older
# commit for something it had built already and test the wrong code.
tar -xmf - -C src
export PATH="$HOME/.cargo/bin:$PATH" CARGO_TARGET_DIR="$PWD/target"
# Rust can be there without the usual links to it.
if ! cargo --version > /dev/null 2>&1; then
    for bin in "$HOME"/.rustup/toolchains/stable-*/bin; do PATH="$bin:$PATH"; done
fi
cargo --version || exit 100
cd src/src-tauri
ffmpeg="$HOME/Library/Application Support/Offspring/ffmpeg/bin/ffmpeg"
cargo check --all-targets
if [ -x "$ffmpeg" ]; then
    OFFSPRING_TEST_FFMPEG="$ffmpeg" cargo test -- --include-ignored
else
    echo "mac-ci: no FFmpeg on this Mac, so the real encodes are skipped"
    cargo test
fi
'

echo "Checking $(git log -1 --format='%h %s' "$sha") on $host"
report pending "Running on our own Mac"
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
git archive --format=tar "$sha" |
    ssh -o BatchMode=yes -o ConnectTimeout=15 "$host" "$(printf 'bash -c %q mac-ci %q' "$remote" "$dir")" > "$log" 2>&1
code=$?

passed="$(sed -nE 's/^test result: .* ([0-9]+) passed.*/\1/p' "$log" | awk '{ n += $1 } END { print n + 0 }')"
if [ $code -eq 0 ] && [ "$passed" -gt 0 ]; then
    state=success; text="$passed tests passed on our own Mac"
elif [ $code -eq 255 ]; then
    state=error; text="The Mac couldn't be reached"
elif [ $code -eq 100 ]; then
    state=error; text="Rust wasn't found on the Mac"
else
    state=failure; text="Failed on our own Mac"
    grep -E "^error|panicked at|\.\.\. FAILED|^test result" -A8 "$log" | head -80
    [ -s "$log" ] && tail -5 "$log"
fi
echo "$text"

# A push may still be on its way when this ran from the hook.
for _ in 1 2 3 4 5 6; do
    report "$state" "$text" && break
    sleep 5
done || true
[ $state = success ]
