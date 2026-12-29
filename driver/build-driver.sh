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

OPTS=(
  --prefix=/usr --sysconfdir=/etc --buildtype=release -Dstrip=true
  -Dvulkan-drivers=intel -Dgallium-drivers= -Dplatforms=x11,wayland
  -Dopengl=false -Dgles1=disabled -Dgles2=disabled -Degl=disabled -Dglx=disabled
  -Dintel-rt=disabled -Dtools= -Dvideo-codecs= -Dbuild-tests=false
  -Dintel-elk=false -Dvulkan-layers= -Ddisplay-info=disabled
)

# Passo 1: driver completo più gli strumenti mesa_clc e vtn_bindgen2.
if [ ! -d ../build ]; then
  meson setup ../build "${OPTS[@]}"
fi
nice -n 10 ninja -C ../build src/intel/vulkan/libvulkan_intel.so
LIB="$WORK/build/src/intel/vulkan/libvulkan_intel.so"

# Passo 2 (PORTABLE=1, per le Release): senza libSPIRV-Tools, che molte
# distribuzioni non installano, riusando gli strumenti del passo 1.
if [ "${PORTABLE:-0}" = 1 ]; then
  mkdir -p "$WORK/tools-bin"
  for t in mesa_clc vtn_bindgen2; do
    ln -sf "$(find "$WORK/build" -name "$t" -type f -perm -u+x | head -n 1)" "$WORK/tools-bin/$t"
  done
  export PATH="$WORK/tools-bin:$PATH"
  if [ ! -d ../build-release ]; then
    meson setup ../build-release "${OPTS[@]}" -Dllvm=disabled -Dspirv-tools=disabled \
      -Dmesa-clc=system -Dprecomp-compiler=system
  fi
  nice -n 10 ninja -C ../build-release src/intel/vulkan/libvulkan_intel.so
  LIB="$WORK/build-release/src/intel/vulkan/libvulkan_intel.so"
fi
echo "Driver compilato: $LIB"

if command -v ppl >/dev/null; then
  ppl intel-fix install --from "$LIB"
else
  echo "Installalo con: ppl intel-fix install --from $LIB"
fi
