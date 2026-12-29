#!/usr/bin/env bash
# Compila il driver Vulkan Intel (ANV) di Mesa 26.3.2 con la patch Gen9 e lo
# installa nel launcher ("Fix OLD Intel Integrated Graphics").
#
# Uso: driver/build-driver.sh [cartella di lavoro]   (predefinita: ~/Progetti/mesa-pp)
# Requisiti: git meson ninja gcc python3 glslang libdrm wayland libx11 llvm clang libclc spirv-llvm-translator
set -euo pipefail

MESA_TAG="mesa-26.3.2"
HERE="$(cd "$(dirname "$0")" && pwd)"
WORK="${1:-$HOME/Progetti/mesa-pp}"
PATCH="$HERE/0001-anv-gen9-stencil-fix.patch"

mkdir -p "$WORK"
cd "$WORK"

if [ ! -d .venv ]; then
  python3 -m venv .venv
  .venv/bin/pip install -q mako pyyaml packaging
fi
export PATH="$WORK/.venv/bin:$PATH"

if [ ! -d src ]; then
  git clone -q --depth 1 --branch "$MESA_TAG" https://gitlab.freedesktop.org/mesa/mesa.git src
fi

cd src
if ! git rev-parse -q --verify pp-gen9-fix >/dev/null; then
  git switch -q -c pp-gen9-fix
  git am -q "$PATCH"
fi
git switch -q pp-gen9-fix

if [ ! -d ../build ]; then
  meson setup ../build \
    --prefix=/usr --sysconfdir=/etc --buildtype=release -Dstrip=true \
    -Dvulkan-drivers=intel -Dgallium-drivers= -Dplatforms=x11,wayland \
    -Dopengl=false -Dgles1=disabled -Dgles2=disabled -Degl=disabled -Dglx=disabled \
    -Dintel-rt=disabled -Dtools= -Ddisplay-info=disabled -Dvideo-codecs= -Dbuild-tests=false \
    -Dintel-elk=false -Dvulkan-layers=
fi

nice -n 10 ninja -C ../build src/intel/vulkan/libvulkan_intel.so

LIB="$WORK/build/src/intel/vulkan/libvulkan_intel.so"
echo "Driver compilato: $LIB"

if command -v ppl >/dev/null; then
  ppl intel-fix install --from "$LIB"
else
  echo "Installalo con: ppl intel-fix install --from $LIB"
fi
