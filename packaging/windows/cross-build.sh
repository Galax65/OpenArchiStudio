#!/usr/bin/env bash
# Build both Windows executables on a single Ubuntu runner. LLVM-MinGW uses the system UCRT.
set -euo pipefail

cd "$(dirname "$0")/../.."
target=x86_64-pc-windows-gnullvm
release=20261215
file="llvm-mingw-$release-ucrt-ubuntu-22.04-x86_64.tar.xz"
tools=$(mktemp -d)
trap 'rm -rf -- "$tools"' EXIT
curl -fsSL --retry 4 "https://github.com/mstorsjo/llvm-mingw/releases/download/$release/$file" -o "$tools/$file"
echo "7f4e94c4c3a22644d55d161c15c3c0cb4aae2373a83af87e460bb8c0af7058be  $tools/$file" | sha256sum -c
tar xf "$tools/$file" -C "$tools"
prefix="$tools/${file%.tar.xz}/bin/x86_64-w64-mingw32"
export CC_x86_64_pc_windows_gnullvm=$prefix-clang
export CXX_x86_64_pc_windows_gnullvm=$prefix-clang++
export AR_x86_64_pc_windows_gnullvm=$prefix-ar
export WINDRES=x86_64-w64-mingw32-windres
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=$CC_x86_64_pc_windows_gnullvm
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUSTFLAGS="-C link-arg=-static"

rustup target add "$target"
cargo build --release --locked --timings --target "$target" --target-dir target -p openarchistudio -p openarchistudio-cli

check_pe() {
  local bin=$1 subsystem=$2
  llvm-readobj-18 --file-headers --coff-imports "$bin" |
    awk -v subsystem="IMAGE_SUBSYSTEM_WINDOWS_$subsystem" '
      $1 == "Machine:" && $2 == "IMAGE_FILE_MACHINE_AMD64" { amd64 = 1 }
      $1 == "Subsystem:" && $2 == subsystem { correct = 1 }
      $1 == "Name:" && tolower($2) ~ /\.dll$/ {
        print "Imports", $2
        imports++
        if (tolower($2) ~ /^(libunwind|libc\+\+|libgcc|libstdc\+\+|libwinpthread|libssp|libatomic|libgomp|vcruntime|msvcp[0-9]|msvcr[0-9]|concrt[0-9])/) {
          print "Unexpected runtime dependency:", $2 > "/dev/stderr"
          failed = 1
        }
      }
      END {
        if (!amd64 || !correct || !imports) {
          print "Expected a Windows x64 executable with imports and subsystem", subsystem > "/dev/stderr"
          failed = 1
        }
        exit failed
      }'
}

bin=target/$target/release
check_pe "$bin/OpenArchiStudio.exe" GUI
check_pe "$bin/openarchistudio-cli.exe" CUI

# icon.rs converts the .res file to COFF with WINDRES. Check the linked
# resource directory, including every resolution listed in the source ICO.
images=$(od -An -tu2 -j4 -N2 assets/app-icon/openarchistudio.ico)
llvm-readobj-18 --coff-resources "$bin/OpenArchiStudio.exe" |
  awk -v expected="$images" '
    $1 == "Type:" { kind = $2 }
    $1 == "Name:" && kind == "ICON" { icons++ }
    $1 == "Name:" && kind == "GROUP_ICON" { groups++ }
    END {
      if (groups != 1 || !icons || icons != expected + 0) {
        print "Expected one Windows icon group with", expected + 0, "images, got", groups + 0, "groups and", icons + 0, "images" > "/dev/stderr"
        exit 1
      }
    }'
