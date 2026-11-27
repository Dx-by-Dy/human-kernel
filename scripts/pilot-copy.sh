#!/usr/bin/env bash
# Builds the clean copy the pilot agent works on (D63, step 4) and checks that it
# holds no part of the solution.
#
#   scripts/pilot-copy.sh DEST
#
# The copy has the framework (with its README and example), the requirements and
# AGENTS.md of examples/prospera, the formatting and lint settings, and a workspace
# manifest that lists the framework crates. It has no sketches, no design documents
# and nothing else of examples/prospera. The copy is a git repository with one commit,
# so what the agent changes is `git diff` away.

set -euo pipefail

if [ $# -ne 1 ]; then
    echo "usage: scripts/pilot-copy.sh DEST" >&2
    exit 2
fi
dest=$1
repo=$(cd "$(dirname "$0")/.." && pwd)
if [ -e "$dest" ] && [ -n "$(ls -A "$dest")" ]; then
    echo "pilot-copy: $dest exists and is not empty" >&2
    exit 2
fi
mkdir -p "$dest"
dest=$(cd "$dest" && pwd)

# ---- copy ---------------------------------------------------------------------------

cd "$repo"
git ls-files -z --cached --others --exclude-standard framework | xargs -0 cp --parents -t "$dest"
cp rustfmt.toml clippy.toml Cargo.lock "$dest/"
mkdir -p "$dest/examples/prospera"
cp examples/prospera/REQUIREMENTS.md examples/prospera/AGENTS.md "$dest/examples/prospera/"

cat > "$dest/Cargo.toml" <<'EOF'
[workspace]
resolver = "3"
members = [
    "framework/hk-core",
    "framework/hk-macros",
    "framework/hk-query",
    "framework/hk-driver",
    "framework/hk-check",
    "framework/example/kernel",
    "framework/example/shell",
    # Add "examples/prospera/kernel" and "examples/prospera/shell" here when you create
    # them. Change nothing else in this file.
]

[workspace.package]
edition = "2024"
version = "0.0.0"
publish = false
EOF

# ---- checks -------------------------------------------------------------------------

failed=0
fail() {
    echo "pilot-copy: $*" >&2
    failed=1
}

cd "$dest"

# Nothing of the sketches, no design documents, no source documents.
found=$(find . -path ./.git -prune -o \( -iname '*sketch*' -o -name ARCHITECTURE.md -o -name DECISIONS.md \
    -o -name 'TODO*.md' -o -name CLAUDE.md -o -iname '*.pdf' \) -print)
[ -z "$found" ] || fail "files that must not be in the copy:"$'\n'"$found"

# Of examples/prospera, only the requirements and AGENTS.md.
listed=$(cd examples/prospera && ls -A | sort | tr '\n' ' ')
[ "$listed" = "AGENTS.md REQUIREMENTS.md " ] || fail "examples/prospera holds more than its two files: $listed"

# The framework does not refer to the example or the sketches (D46).
found=$(grep -rniIl 'prospera\|sketch' framework rustfmt.toml clippy.toml || true)
[ -z "$found" ] || fail "the framework refers to the example or the sketches:"$'\n'"$found"

# No name of the sketch of the solution: compound identifiers of its items that the
# framework does not define itself. `EmailError` is a generic name the check tool's
# fixtures use too.
allowed=' EmailError with_context '
defined() {
    grep -rhoE '(struct|enum|fn|const|trait|type|mod) [A-Za-z_][A-Za-z0-9_]*' "$@" --include='*.rs' \
        | awk '{print $NF}' | sort -u
}
names=$(comm -23 <(defined "$repo/sketches") <(defined "$repo/framework") | grep -E '_|[A-Z][a-z0-9]+[A-Z]' || true)
for name in $names; do
    case "$allowed" in *" $name "*) continue ;; esac
    hits=$(grep -rlw --exclude-dir=.git -- "$name" . || true)
    [ -z "$hits" ] || fail "the name \`$name\` of the sketch is in:"$'\n'"$hits"
done

# The copy builds, and the framework's example passes the check tool. The build also
# drops the packages of the sketches from the copied Cargo.lock.
cargo build --workspace --quiet || fail "the copy does not build"
cargo run --quiet -p hk-check -- framework/example >/dev/null || fail "hk-check reports errors on the example"
! grep -qi 'prospera\|sketch' Cargo.lock || fail "Cargo.lock still names the sketches"

if [ $failed -ne 0 ]; then
    echo "pilot-copy: the copy in $dest is not clean" >&2
    exit 1
fi

git init --quiet
git add -A
git -c user.name=pilot -c user.email=pilot@localhost commit --quiet -m "Clean copy for the pilot"
echo "pilot-copy: clean copy in $dest"
