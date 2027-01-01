#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
case "${1-}" in
 dev) name='Mandoor Dev'; id=local.mandoor.dev; bin=mandoor-dev; icon=icon-dev; features=desktop ;;
 prod) name=Mandoor; id=local.mandoor; bin=mandoor; icon=icon; features=desktop,production ;;
 *) echo 'Usage: scripts/package-linux.sh dev|prod' >&2; exit 2 ;;
esac
target=${CARGO_TARGET_DIR:-target}
cargo build --locked --release --features "$features"
prefix="$target/packages/$bin/usr"
install -Dm755 "$target/release/mandoor" "$prefix/bin/$bin"
"$prefix/bin/$bin" --verify-desktop "$id"
install -Dm644 "assets/$icon.png" "$prefix/share/icons/hicolor/1024x1024/apps/$id.png"
mkdir -p "$prefix/share/applications"
cat > "$prefix/share/applications/$id.desktop" <<DESKTOP
[Desktop Entry]
Name=$name
Type=Application
Exec=$bin
Icon=$id
StartupWMClass=$id
Terminal=false
Categories=Development;
DESKTOP
tar -C "$target/packages/$bin" -czf "$target/packages/$bin-linux.tar.gz" usr
archive=$("$prefix/bin/$bin" --package-name)
case "$archive" in "mandoor-$1-linux-"*".tar.gz") ;; *) echo "Unexpected update archive" >&2; exit 1 ;; esac
cp "$target/packages/$bin-linux.tar.gz" "$target/packages/$archive"
