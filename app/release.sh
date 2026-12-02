#!/bin/sh
# Makes a Glint release for the updater and, with --publish, puts it on GitHub.
#
#   app/release.sh 0.1.1 --notes "What changed"            # build into target/release/dist-0.1.1
#   app/release.sh 0.1.1 --notes-file notes.md --publish   # … and create the GitHub release
#   app/release.sh 0.1.1 --mirror-only                     # only the source repo's release page
#   app/release.sh 0.1.1 --check [--notes-file notes.md]   # only check that a release can go out
#
# Steps: set the version in Cargo.toml, app/Cargo.toml and app/tauri.conf.json; build Glint.app
# and its disk image (app/bundle-macos.sh --dmg); pack Glint.app into a .app.tar.gz; sign it with
# the updater key; write latest.json. --publish then runs `gh release create` on the public
# releases repo, and every installed Glint sees the update within six hours. It also creates (or
# updates) the release of the same tag on the source repo, with no files: its notes start with a
# link to the downloads, so a link shared to the source repo's release still leads to them.
# --mirror-only does just that for an existing release (its notes are taken from it).
# --check builds and publishes nothing: it checks the version, git, the tag, the keys, the notes
# and free disk, then runs the tests, clippy, the token check, the docs build and the end-to-end
# run against a throwaway glintd. --publish runs the quick half of it (not the tests) first.
#
# Environment:
#   GLINT_UPDATER_KEY       private key file   (default ~/.glint-release/updater.key)
#   TAURI_SIGNING_PRIVATE_KEY_PASSWORD         (default empty: the key has no password)
#   GLINT_RELEASES_REPO     GitHub repo        (default sodx/glint-releases)
#   GLINT_SOURCE_REPO       the code's repo    (default sodx/glint)
#   GH                      the GitHub CLI     (default gh)
#   GLINT_RELEASE_BASE_URL  where the archive is downloaded from
#                           (default https://github.com/$GLINT_RELEASES_REPO/releases/download/v$version)
#   TAURI                   the Tauri CLI      (default `npx --yes @tauri-apps/cli@2`)
#   GLINT_SKIP_BUILD=1      reuse the binaries already built
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

usage() { sed -n '2,7p' "$0" | sed 's/^# \{0,1\}//' >&2; exit 2; }

version=""
notes=""
publish=""
mirror_only=""
check=""
while [ $# -gt 0 ]; do
  case "$1" in
    --notes) notes="$2"; shift 2 ;;
    --notes-file) notes=$(cat "$2"); shift 2 ;;
    --publish) publish=1; shift ;;
    --mirror-only) mirror_only=1; shift ;;
    --check) check=1; shift ;;
    -h|--help) usage ;;
    -*) echo "unknown option $1" >&2; usage ;;
    *) version="$1"; shift ;;
  esac
done
echo "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' || { echo "give a version like 0.1.1" >&2; usage; }
gh="${GH:-gh}"
repo="${GLINT_RELEASES_REPO:-sodx/glint-releases}"
source_repo="${GLINT_SOURCE_REPO:-sodx/glint}"

# The source repo's release of this tag: no files (they live on $repo, uploaded once), notes that
# start with the link to them. Created when the tag is on the source repo, else updated if it
# exists; otherwise says how to do it once the tag is pushed.
mirror() {
  tag="v$version"
  page="https://github.com/$repo/releases/tag/$tag"
  body=$(mktemp)
  { printf '**Download Glint %s for Mac:** %s (disk image; installed copies update themselves).

' "$version" "$page"
    printf '%s
' "$1"; } > "$body"
  if "$gh" release view "$tag" --repo "$source_repo" >/dev/null 2>&1; then
    "$gh" release edit "$tag" --repo "$source_repo" --title "Glint $version" --notes-file "$body"
    echo "updated https://github.com/$source_repo/releases/tag/$tag"
  elif "$gh" api "repos/$source_repo/git/ref/tags/$tag" >/dev/null 2>&1; then
    "$gh" release create "$tag" --repo "$source_repo" --title "Glint $version" --notes-file "$body" --verify-tag
    echo "created https://github.com/$source_repo/releases/tag/$tag"
  else
    echo "no tag $tag on $source_repo yet: push it, then run app/release.sh $version --mirror-only"
  fi
  rm -f "$body"
}

# The checks: each prints one line, ✓ or ✗, and a failure makes the script stop at the end.
bad=0
ok() { printf '  \342\234\223  %s\n' "$1"; }
no() { printf '  \342\234\227  %s\n' "$1"; bad=1; }
quick_checks() {
  have=$(sed -n '/^\[workspace\.package\]/,/^\[/ s/^version = "\(.*\)"/\1/p' Cargo.toml)
  newer=$(python3 -c "import sys; p=lambda s: tuple(map(int, s.split('.'))); print(int(p(sys.argv[1]) > p(sys.argv[2])))" "$version" "$have")
  [ "$newer" = 1 ] && ok "version $version is newer than $have" || no "version $version is not newer than $have in Cargo.toml"
  [ "$(git rev-parse --abbrev-ref HEAD)" = main ] && ok "on main" || no "not on main ($(git rev-parse --abbrev-ref HEAD))"
  [ -z "$(git status --porcelain --untracked-files=no)" ] && ok "no uncommitted changes" || no "uncommitted changes: commit them first"
  if git fetch -q origin main 2>/dev/null; then
    [ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] && ok "main matches origin/main" || no "main and origin/main differ: push or pull first"
  else no "could not fetch origin"; fi
  git rev-parse -q --verify "refs/tags/v$version" >/dev/null && no "tag v$version exists already" || ok "no tag v$version yet"
  if "$gh" auth status >/dev/null 2>&1; then
    ok "gh is signed in"
    "$gh" release view "v$version" --repo "$repo" >/dev/null 2>&1 && no "release v$version exists on $repo" || ok "no release v$version on $repo yet"
  else no "gh is not signed in (gh auth login)"; fi
  key="${GLINT_UPDATER_KEY:-$HOME/.glint-release/updater.key}"
  [ -f "$key" ] && ok "updater key at $key" || no "no updater key at $key (see docs/RELEASING.md)"
  if [ -z "$notes" ]; then no "no notes: pass --notes or --notes-file"
  elif printf '%s' "$notes" | grep -q "$(printf '\342\200\224')\|$(printf '\342\200\223')"; then no "the notes have an em or en dash"
  else ok "notes: $(printf '%s' "$notes" | head -1 | cut -c1-60)"; fi
  free=$(df -g "$root" | awk 'NR==2 {print $4}')
  [ "${free:-0}" -ge 8 ] && ok "${free} GB free" || no "only ${free} GB free; a build needs about 8"
}
full_checks() {
  export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}" CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_DEBUG=0
  log="$root/target/release-check.log"; : > "$log"
  run() { what="$1"; shift; if "$@" >> "$log" 2>&1; then ok "$what"; else no "$what (see $log)"; fi; }
  run "cargo test --workspace" cargo test --release --workspace
  run "clippy, workspace" cargo clippy --release --workspace --all-targets -- -D warnings
  run "clippy, app" sh -c 'cd app && cargo clippy --release -- -D warnings'
  run "design tokens" "${PYTHON:-python3}" ui/check_tokens.py
  before=$(shasum ui/index.html)
  run "docs build" "${PYTHON:-python3}" ui/docs/build.py
  [ "$before" = "$(shasum ui/index.html)" ] && ok "docs in ui/index.html are current" || no "ui/docs/build.py changed ui/index.html: commit it"
  run "build glintd" cargo build --release -p glintd -p glint-cli
  sb=$(mktemp -d); port=23891
  GLINT_ADDR="127.0.0.1:$port" GLINT_DB="$sb/glint.db" "$CARGO_TARGET_DIR/release/glintd" >> "$log" 2>&1 &
  pid=$!
  # Wait until it answers (up to 30 s): a fresh build or a busy machine can take longer than a second,
  # and a run against a glintd that is not listening yet fails for no reason in the code.
  for _ in $(seq 1 120); do
    nc -z 127.0.0.1 "$port" 2>/dev/null && break
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.25
  done
  run "end-to-end" env GLINT_URL="http://127.0.0.1:$port" python3 examples/e2e/run.py
  kill "$pid" 2>/dev/null; rm -rf "$sb"
}
if [ -n "$check" ]; then
  echo "checking release $version"
  quick_checks
  full_checks
  [ "$bad" = 0 ] && { echo "ready to release $version"; exit 0; } || { echo "not ready"; exit 1; }
fi
if [ -n "$publish" ]; then
  echo "checking before publishing $version"
  quick_checks
  [ "$bad" = 0 ] || { echo "not publishing; app/release.sh $version --check runs every check" >&2; exit 1; }
fi

if [ -n "$mirror_only" ]; then
  # The notes of the existing release, unless given.
  [ -n "$notes" ] || notes=$("$gh" release view "v$version" --repo "$repo" --json body --jq .body) \
    || { echo "no release v$version on $repo" >&2; exit 1; }
  mirror "$notes"
  exit 0
fi
[ -n "$notes" ] || notes="Glint $version"

key="${GLINT_UPDATER_KEY:-$HOME/.glint-release/updater.key}"
[ -f "$key" ] || { echo "no updater key at $key (see docs/RELEASING.md)" >&2; exit 1; }
base="${GLINT_RELEASE_BASE_URL:-https://github.com/$repo/releases/download/v$version}"
tauri="${TAURI:-npx --yes @tauri-apps/cli@2}"

# 1. The version, everywhere it is written.
sed -i '' -E "/^\[workspace\.package\]/,/^\[/ s/^version = \".*\"/version = \"$version\"/" Cargo.toml
sed -i '' -E "1,/^version = / s/^version = \".*\"/version = \"$version\"/" app/Cargo.toml
sed -i '' -E "1,/\"version\":/ s/\"version\": \"[^\"]*\"/\"version\": \"$version\"/" app/tauri.conf.json
# The SDKs name their version in every event (`origin.sdk`), so support can tell what a Mac runs.
v='[0-9]+\.[0-9]+\.[0-9]+'
sed -i '' -E "s#(glint-(browser|metro|react-native|php|python)/)$v#\1$version#" sdks/browser/glint.js sdks/js/src/metro.cjs sdks/js/src/react-native-core.js sdks/php/src/Transport.php sdks/python/glint/_origin.py
sed -i '' -E "s#^export const VERSION = \"$v\"#export const VERSION = \"$version\"#" sdks/js/src/index.js
sed -i '' -E "s#^__version__ = \"$v\"#__version__ = \"$version\"#" sdks/python/glint/__init__.py
sed -i '' -E "1,5 s#\"version\": \"$v\"#\"version\": \"$version\"#" sdks/js/package.json sdks/browser/package.json
sed -i '' -E "s#^version = \"$v\"#version = \"$version\"#" sdks/python/pyproject.toml
# The Chrome extension's copy in ~/.glint/extension is replaced when its manifest names an older version.
sed -i '' -E "1,5 s#\"version\": \"$v\"#\"version\": \"$version\"#" extension/manifest.json
cp sdks/browser/glint.js extension/glint.js   # the extension runs this copy of the browser script
grep -q "^version = \"$version\"" Cargo.toml && grep -q "^version = \"$version\"" app/Cargo.toml \
  && grep -q "\"version\": \"$version\"" app/tauri.conf.json && grep -q "\"version\": \"$version\"" extension/manifest.json || { echo "could not set the version" >&2; exit 1; }
echo "version $version"

# 2. Glint.app and the disk image.
app/bundle-macos.sh --dmg

# A shared target folder can get another checkout's binaries between build and copy: make sure
# the bundle carries this version before anything is signed.
built="$root/target/release/Glint.app/Contents"
for tool in "$built/Resources/bin/glint" "$built/MacOS/glintd"; do
  have=$("$tool" --version 2>/dev/null | awk '{print $2}')
  [ "$have" = "$version" ] || { echo "$tool is version '${have:-unknown}', not $version; build again" >&2; exit 1; }
done

# 3. The updater archive, signed. Tauri's updater on macOS replaces the whole Glint.app with it,
# so the new glintd and glint come along.
arch=$(uname -m)
case "$arch" in arm64) target=darwin-aarch64 ;; x86_64) target=darwin-x86_64 ;; *) echo "unknown arch $arch" >&2; exit 1 ;; esac
dist="$root/target/release/dist-$version"
rm -rf "$dist"
mkdir -p "$dist"
archive="Glint-$version-macos-$arch.app.tar.gz"
COPYFILE_DISABLE=1 tar -C "$root/target/release" -czf "$dist/$archive" Glint.app
mv "$root/target/release/Glint-$version-macos-$arch.dmg" "$dist/"
TAURI_SIGNING_PRIVATE_KEY_PASSWORD="${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}" \
  $tauri signer sign -f "$key" "$dist/$archive" >/dev/null
[ -s "$dist/$archive.sig" ] || { echo "signing failed" >&2; exit 1; }

# 4. latest.json, the file every installed Glint asks for.
NOTES="$notes" VERSION="$version" TARGET="$target" URL="$base/$archive" SIG="$dist/$archive.sig" python3 - > "$dist/latest.json" <<'EOF'
import datetime, json, os
print(json.dumps({
    "version": os.environ["VERSION"],
    "notes": os.environ["NOTES"],
    "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "platforms": {os.environ["TARGET"]: {"signature": open(os.environ["SIG"]).read().strip(), "url": os.environ["URL"]}},
}, indent=2))
EOF
printf '%s\n' "$notes" > "$dist/notes.md"
echo "release files in $dist:"
ls -1 "$dist" | sed 's/^/  /'

# 5. Publish.
if [ -n "$publish" ]; then
  "$gh" release create "v$version" --repo "$repo" --title "Glint $version" --notes-file "$dist/notes.md" \
    "$dist/$archive" "$dist/$archive.sig" "$dist/Glint-$version-macos-$arch.dmg" "$dist/latest.json"
  echo "published https://github.com/$repo/releases/tag/v$version"
  mirror "$notes"
  echo "now commit the version bump: git commit -am \"Release $version\" && git tag v$version"
else
  echo "not published; run again with --publish, or upload these files to a release v$version on $repo"
fi
