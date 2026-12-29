#!/usr/bin/env bash
# Impacchetta il driver Vulkan Intel (ANV) patchato per la distribuzione su GitHub Releases.
#
# Prima compila con: PORTABLE=1 driver/build-driver.sh
#
# Uso: driver/package-driver.sh [percorso/libvulkan_intel.so]
# Predefinito: ~/Progetti/mesa-pp/build-release/src/intel/vulkan/libvulkan_intel.so
# Output:
#   dist/anv-gen9-fix-x86_64.tar.zst
#   dist/anv-gen9-fix-x86_64.tar.zst.sha256
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$HERE/.." && pwd)"
SRC_LIB="${1:-$HOME/Progetti/mesa-pp/build-release/src/intel/vulkan/libvulkan_intel.so}"

if [ ! -f "$SRC_LIB" ]; then
  echo "Errore: driver non trovato in $SRC_LIB" >&2
  exit 1
fi

# Ricava la versione di Mesa dal file VERSION del sorgente accanto al build,
# altrimenti usa il tag di riferimento di build-driver.sh.
MESA_VERSION=""
BUILD_DIR="$(cd "$(dirname "$SRC_LIB")/../../.." 2>/dev/null && pwd || true)"
if [ -n "$BUILD_DIR" ] && [ -f "$BUILD_DIR/../src/VERSION" ]; then
  MESA_VERSION="mesa-$(tr -d '[:space:]' < "$BUILD_DIR/../src/VERSION")"
elif [ -f "$HERE/build-driver.sh" ]; then
  MESA_VERSION="$(sed -n 's/^MESA_TAG="\([^"]*\)"/\1/p' "$HERE/build-driver.sh" | head -n 1)"
fi
MESA_VERSION="${MESA_VERSION:-mesa-unknown}"
BUILD_DATE="$(date -u +%Y-%m-%d)"
VERSION_STR="${MESA_VERSION} (${BUILD_DATE})"

DIST_DIR="$REPO_ROOT/dist"
ARCHIVE_NAME="anv-gen9-fix-x86_64.tar.zst"
SHA_NAME="${ARCHIVE_NAME}.sha256"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

cp -f "$SRC_LIB" "$STAGE/libvulkan_intel.so"
strip --strip-unneeded "$STAGE/libvulkan_intel.so"
printf '%s\n' "$VERSION_STR" > "$STAGE/VERSION"

if strings "$STAGE/libvulkan_intel.so" | grep -F "$HOME" >/dev/null; then
  echo "Errore: il driver contiene percorsi personali ($HOME)" >&2
  exit 1
fi
cat > "$STAGE/LICENSE" <<'EOF'
Mesa 3D Graphics Library, Intel Vulkan driver (ANV), modified for Gen9 GPUs.
Source: https://gitlab.freedesktop.org/mesa/mesa
Patch:  https://github.com/Aminecraft22/petit-anime-game-launcher/tree/main/driver

EOF
sed -e '1,/^License-Text:/d' -e 's/<year> <copyright holders>/the Mesa contributors/' \
  "$BUILD_DIR/../src/licenses/MIT" >> "$STAGE/LICENSE"

mkdir -p "$DIST_DIR"
tar --zstd --owner=0 --group=0 --numeric-owner -cf "$DIST_DIR/$ARCHIVE_NAME" -C "$STAGE" libvulkan_intel.so VERSION LICENSE
(
  cd "$DIST_DIR"
  sha256sum "$ARCHIVE_NAME" > "$SHA_NAME"
)

echo "Archivio creato: $DIST_DIR/$ARCHIVE_NAME"
echo "Checksum creato: $DIST_DIR/$SHA_NAME"
echo "Versione:        $VERSION_STR"
cat "$DIST_DIR/$SHA_NAME"
