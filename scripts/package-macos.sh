#!/bin/sh
# Build independent .app bundles, regardless of the selected optimization level.
set -eu
cd "$(dirname "$0")/.."
case "${1-}" in
  dev)  name='Mandoor Dev'; id=local.mandoor.dev; icon=icon-dev; features=desktop ;;
  prod) name=Mandoor; id=local.mandoor; icon=icon; features=desktop,production ;;
  *) echo 'Usage: scripts/package-macos.sh dev|prod [debug|release]' >&2; exit 2 ;;
esac
case "${2-debug}" in
  debug) profile=debug; flag= ;;
  release) profile=release; flag=--release ;;
  *) exit 2 ;;
esac
target=${CARGO_TARGET_DIR:-target}
cargo build --locked --bin mandoor --features "$features" $flag
bin="$target/$profile/mandoor"
app_dir=${MANDOOR_APP_DIR:-"$target/apps"}
contents="$app_dir/$name.app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
# Replace the executable atomically, even if a previous build is running.
install -m 755 "$bin" "$contents/MacOS/mandoor.new"
"$contents/MacOS/mandoor.new" --verify-desktop "$id"
version=$("$contents/MacOS/mandoor.new" --version | awk '{print $NF}')
cp "assets/$icon.icns" "$contents/Resources/AppIcon.icns"
mv "$contents/MacOS/mandoor.new" "$contents/MacOS/mandoor"
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>$name</string>
<key>CFBundleDisplayName</key><string>$name</string>
<key>CFBundleIdentifier</key><string>$id</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleExecutable</key><string>mandoor</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$contents/Info.plist"
codesign --force --sign - "$app_dir/$name.app"
codesign --verify --strict "$app_dir/$name.app"
echo "$app_dir/$name.app"
