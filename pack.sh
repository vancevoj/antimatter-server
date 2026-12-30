#!/bin/bash
# pack.sh [TARGET...]: builds the library for each target and lays the bundle out in package/. calcite --pack-plugin package makes the archive.
set -e; cd "$(dirname "$0")"; export PATH=$HOME/.cargo/bin:$PATH
declare -A T=([linux-x64]=x86_64-unknown-linux-gnu.2.28 [linux-arm64]=aarch64-unknown-linux-gnu.2.28 [windows-x64]=x86_64-pc-windows-gnu [macos-arm64]=aarch64-apple-darwin [macos-x64]=x86_64-apple-darwin)
declare -A E=([linux]=so [windows]=dll [macos]=dylib)
mkdir -p target package/native package/assets; cp plugin.toml package/; cp LICENSE.md THIRD_PARTY.txt package/assets/
# No path of this computer in what others get.
export RUSTFLAGS="--remap-path-prefix=$HOME/.cargo/registry/src=crates --remap-path-prefix=$PWD=antimatter-server"
for t in "${@:-linux-x64}"; do
  [ "${t%%-*}" = macos ] && F="$RUSTFLAGS -Clink-arg=-Wl,-install_name,@rpath/antimatter-server.dylib" || F=$RUSTFLAGS
  RUSTFLAGS=$F nice cargo zigbuild --release --lib --target "${T[$t]}" > target/pack.txt 2>&1 || { grep -E "^error" -A8 target/pack.txt; exit 1; }
  r=${T[$t]%.2.28}; e=${E[${t%%-*}]}; p=lib; [ $e = dll ] && p=
  cp "target/$r/release/${p}antimatter_server.$e" "package/native/$t.$e"; ls -la "package/native/$t.$e" | awk '{print $5, $9}'
done
