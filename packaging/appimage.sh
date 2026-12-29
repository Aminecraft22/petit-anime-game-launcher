#!/usr/bin/env bash
# Crea l'AppImage. Pensato per il contenitore debian:trixie della CI: la glibc
# usata qui è la versione minima richiesta a chi scarica l'AppImage.
# Requisiti: binari già compilati, linuxdeploy-x86_64.AppImage e
# linuxdeploy-plugin-gtk.sh / linuxdeploy-plugin-gstreamer.sh in $TOOLS.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TOOLS="${TOOLS:?cartella con linuxdeploy}"
VERSION="${VERSION:?versione}"
ID=io.github.aminecraft22.PetitAnimeGameLauncher
APPDIR="$ROOT/target/AppDir"
export PATH="$TOOLS:$PATH" APPIMAGE_EXTRACT_AND_RUN=1 DEPLOY_GTK_VERSION=4

rm -rf "$APPDIR"
mkdir -p "$ROOT/dist"
"$TOOLS/linuxdeploy-x86_64.AppImage" --appdir "$APPDIR" \
  --executable "$ROOT/target/release/petit-anime-game-launcher" \
  --executable "$ROOT/target/release/ppl" \
  --desktop-file "$ROOT/assets/$ID.desktop" \
  --icon-file "$ROOT/assets/icons/hicolor/512x512/apps/$ID.png" \
  --icon-file "$ROOT/assets/icons/hicolor/128x128/apps/$ID.png" \
  --plugin gtk --plugin gstreamer

# Il plugin GTK forza tema e X11: libadwaita ha il suo tema e gira su Wayland.
sed -i -E '/GTK_THEME|GDK_BACKEND/d' "$APPDIR"/apprun-hooks/*gtk*.sh

LDAI_OUTPUT="$ROOT/dist/petit-anime-game-launcher-$VERSION-x86_64.AppImage" \
  "$TOOLS/linuxdeploy-x86_64.AppImage" --appdir "$APPDIR" --output appimage
