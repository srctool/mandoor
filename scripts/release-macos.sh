#!/bin/sh
# Prepare a signed distribution ZIP. This script never creates tags or publishes.
set -eu
cd "$(dirname "$0")/.."
fail() { echo "$*" >&2; exit 1; }
case "${1-}" in
  dev) name='Mandoor Dev'; id=local.mandoor.dev ;;
  prod) name=Mandoor; id=local.mandoor ;;
  *) fail 'Usage: scripts/release-macos.sh dev|prod vX.Y.Z [--check]' ;;
esac
tag=${2-}
case "${3-}" in ''|--check) ;; *) fail "Unknown option" ;; esac
[ "$#" -le 3 ] || fail "Unexpected arguments"
version=$(awk -F'"' '/^\[package\]/{pkg=1; next} /^\[/{pkg=0} pkg && /^version *= *"/{print $2}' Cargo.toml)
printf '%s\n' "$version" | grep -Eq '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' || fail 'Expected a stable Cargo version'
[ "$tag" = "v$version" ] || fail "Expected tag v$version"
head=$(git rev-parse --verify HEAD)
commit=$(git rev-parse --verify "refs/tags/$tag^{commit}") || fail "Missing release tag"
[ "$head" = "$commit" ] || fail "Release tag must point to HEAD"
changes=$(git status --porcelain --untracked-files=normal)
[ -z "$changes" ] || fail "Release requires a clean checkout"

verify_metadata() {
    info="$1/Contents/Info.plist"
    [ "$(plutil -extract CFBundleShortVersionString raw "$info")" = "$version" ] || fail "Bundle version mismatch"
    [ "$(plutil -extract CFBundleIdentifier raw "$info")" = "$id" ] || fail "Bundle identity mismatch"
    [ "$(plutil -extract CFBundleExecutable raw "$info")" = mandoor ] || fail "Unexpected bundle executable"
}

target=${CARGO_TARGET_DIR:-target}
if [ "${3-}" = --check ]; then
    verify_metadata "$target/apps/$name.app"
    echo "Checked $tag and $id metadata only"
    exit 0
fi
: "${MANDOOR_SIGN_IDENTITY:?Developer ID Application identity required}"
: "${MANDOOR_TEAM_ID:?Apple team ID required}"
printf '%s\n' "$MANDOOR_TEAM_ID" | grep -Eq '^[A-Z0-9]{10}$' || fail "Invalid Apple team ID"
export MANDOOR_TEAM_ID
: "${MANDOOR_NOTARY_PROFILE:?Keychain profile required}"
verify_signature() {
    codesign --verify --deep --strict --verbose=2 "$1"
    details=$(codesign -dv --verbose=4 "$1" 2>&1)
    printf '%s\n' "$details" | grep -Fxq "TeamIdentifier=$MANDOOR_TEAM_ID" || fail "Unexpected signing team"
    printf '%s\n' "$details" | grep -q '^Authority=Developer ID Application:' || fail "Developer ID required"
    printf '%s\n' "$details" | grep -q 'flags=.*runtime' || fail "Hardened runtime missing"
    printf '%s\n' "$details" | grep -q '^Timestamp=' || fail "Secure timestamp missing"
}

mkdir -p "$target/distribution"
stage=$(mktemp -d "$target/distribution/.stage.XXXXXXXX")
echo "Staging in $stage"
MANDOOR_APP_DIR="$stage" scripts/package-macos.sh "$1" release
app="$stage/$name.app"
verify_metadata "$app"
codesign --force --options runtime --timestamp --sign "$MANDOOR_SIGN_IDENTITY" "$app"
verify_signature "$app"
ditto -c -k --keepParent "$app" "$stage/submission.zip"
xcrun notarytool submit "$stage/submission.zip" --keychain-profile "$MANDOOR_NOTARY_PROFILE" --wait --output-format json > "$stage/result.json"
[ "$(plutil -extract status raw "$stage/result.json")" = Accepted ] || fail "Notarization was not accepted"
xcrun stapler staple "$app"
ditto -c -k --keepParent "$app" "$stage/final.zip"
ditto -x -k "$stage/final.zip" "$stage/check"
checked="$stage/check/$name.app"
verify_metadata "$checked"
verify_signature "$checked"
xcrun stapler validate "$checked"
spctl --assess --type execute --verbose=2 "$checked"
arch=$(lipo -archs "$checked/Contents/MacOS/mandoor")
case "$arch" in arm64|x86_64) ;; *) fail "Unexpected CPU architecture" ;; esac
out="$target/distribution/mandoor-$1-macos-$arch-$tag.zip"
[ ! -e "$out" ] || fail "Release archive already exists"
"$checked/Contents/MacOS/mandoor" --verify-desktop "$id" "$(basename "$out")"
"$checked/Contents/MacOS/mandoor" --verify-release-archive "$stage/final.zip"
mv "$stage/final.zip" "$out"
echo "Verified $out"
