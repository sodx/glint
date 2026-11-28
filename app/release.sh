#!/bin/sh
# Makes a Glint release for the updater and, with --publish, puts it on GitHub.
#
#   app/release.sh 0.1.1 --notes "What changed"            # build into target/release/dist-0.1.1
#   app/release.sh 0.1.1 --notes-file notes.md --publish   # … and create the GitHub release
#   app/release.sh 0.1.1 --mirror-only                     # only the source repo's release page
#
# Steps: set the version in Cargo.toml, app/Cargo.toml and app/tauri.conf.json; build Glint.app
# and its disk image (app/bundle-macos.sh --dmg); pack Glint.app into a .app.tar.gz; sign it with
# the updater key; write latest.json. --publish then runs `gh release create` on the public
# releases repo, and every installed Glint sees the update within six hours. It also creates (or
# updates) the release of the same tag on the source repo, with no files: its notes start with a
# link to the downloads, so a link shared to the source repo's release still leads to them.
# --mirror-only does just that for an existing release (its notes are taken from it).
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
while [ $# -gt 0 ]; do
  case "$1" in
    --notes) notes="$2"; shift 2 ;;
    --notes-file) notes=$(cat "$2"); shift 2 ;;
    --publish) publish=1; shift ;;
    --mirror-only) mirror_only=1; shift ;;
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
sed -i '' -E "1,5 s#\"version\": \"$v\"#\"version\": \"$version\"#" sdks/js/package.json
sed -i '' -E "s#^version = \"$v\"#version = \"$version\"#" sdks/python/pyproject.toml
grep -q "^version = \"$version\"" Cargo.toml && grep -q "^version = \"$version\"" app/Cargo.toml \
  && grep -q "\"version\": \"$version\"" app/tauri.conf.json || { echo "could not set the version" >&2; exit 1; }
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
