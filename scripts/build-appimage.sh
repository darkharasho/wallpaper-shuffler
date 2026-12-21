#!/usr/bin/env bash
# Builds the release AppImage, latest-linux.yml (electron-updater bridge) and SHA256SUMS.
#   scripts/build-appimage.sh <version>
# Output: $DIST_DIR (default dist/) with Wallpaper-Shuffler-<version>-linux-x86_64.AppImage.
# Needs: cargo, curl, desktop-file-validate, libfuse2 (appimagetool runs as an AppImage).
set -euo pipefail
VERSION=${1:?usage: build-appimage.sh <version>}
cd "$(dirname "${BASH_SOURCE[0]}")/.."
ROOT=$PWD
# Absolute: appimagetool --appimage-extract-and-run changes directory.
DIST=$(realpath -m "${DIST_DIR:-dist}")
WORK=$(realpath -m "${WORK_DIR:-target/appimage}")
IMAGE="Wallpaper-Shuffler-$VERSION-linux-x86_64.AppImage"

# Build paths must not leak into the binary (panic locations, debug info). The more specific
# prefix goes last: rustc uses the last matching --remap-path-prefix.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/home/user --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$ROOT=/build"

cargo build --release --locked --bins

# Fail on any build-machine path left in the release artifacts. Run on the unpacked binary
# (the AppImage is compressed) and on the text files that ship beside it.
scripts/check-no-build-paths.sh "${CARGO_TARGET_DIR:-target}/release/wallpaper-shuffler"

rm -rf "$WORK"
mkdir -p "$DIST" "$WORK"
app="$WORK/AppDir"
install -Dm755 "${CARGO_TARGET_DIR:-target}/release/wallpaper-shuffler" "$app/usr/bin/wallpaper-shuffler"
install -Dm755 packaging/linux/AppRun "$app/AppRun"
install -Dm644 packaging/linux/wallpaper-shuffler.desktop "$app/wallpaper-shuffler.desktop"
install -Dm644 packaging/linux/wallpaper-shuffler.desktop "$app/usr/share/applications/wallpaper-shuffler.desktop"
install -Dm644 assets/icons/icon_512.png "$app/wallpaper-shuffler.png"
for s in 48 64 128 256 512; do
  install -Dm644 "assets/icons/icon_$s.png" "$app/usr/share/icons/hicolor/${s}x${s}/apps/wallpaper-shuffler.png"
done
desktop-file-validate "$app/wallpaper-shuffler.desktop"

# Pinned releases, checked against their SHA-256s. The runtime is passed in so appimagetool
# doesn't fetch "continuous". Cached in $WORK between local runs.
cd "$WORK"
[ -f appimagetool ] || curl -fsSLo appimagetool https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
[ -f runtime-x86_64 ] || curl -fsSLo runtime-x86_64 https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
sha256sum -c - <<'SUMS'
ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0  appimagetool
2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  runtime-x86_64
SUMS
chmod +x appimagetool
cd "$ROOT"
# --appimage-extract-and-run: no FUSE needed to run the tool itself.
ARCH=x86_64 "$WORK/appimagetool" --appimage-extract-and-run --no-appstream \
  --runtime-file "$WORK/runtime-x86_64" "$app" "$DIST/$IMAGE"

# electron-updater metadata: lets 2.x installs update into this build.
"${CARGO_TARGET_DIR:-target}/release/gen-latest-yml" "$DIST/$IMAGE" "$VERSION" > "$DIST/latest-linux.yml"
(cd "$DIST" && rm -f SHA256SUMS && sha256sum -- "$IMAGE" latest-linux.yml > SHA256SUMS)
scripts/check-no-build-paths.sh "$DIST/latest-linux.yml" "$DIST/SHA256SUMS"
ls -la "$DIST"
