#!/usr/bin/env bash
# On Ubuntu 24.04 install gcc-mingw-w64-x86-64-win32, g++-mingw-w64-x86-64-win32,
# binutils-mingw-w64-x86-64 and llvm-18. Build one entry of the release matrix.
set -euo pipefail

if [[ $# != 1 ]]; then
  echo "Usage: $0 openarchistudio|openarchistudio-cli" >&2
  exit 2
fi
case "$1" in
  openarchistudio)     exe=OpenArchiStudio.exe; subsystem=GUI ;;
  openarchistudio-cli) exe=openarchistudio-cli.exe; subsystem=CUI ;;
  *) echo "Unknown Windows package: $1" >&2; exit 2 ;;
esac

cd "$(dirname "$0")/../.."
target=x86_64-pc-windows-gnu
prefix=x86_64-w64-mingw32
export CC_x86_64_pc_windows_gnu=$prefix-gcc-win32
export CXX_x86_64_pc_windows_gnu=$prefix-g++-win32
export AR_x86_64_pc_windows_gnu=$prefix-ar
export WINDRES=$prefix-windres
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=$CC_x86_64_pc_windows_gnu
# Keep the MinGW runtime in the executables. Windows supplies msvcrt.dll.
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C link-arg=-static -C link-arg=-static-libgcc"

rustup target add "$target"
cargo build --release --locked --timings --target "$target" --target-dir target -p "$1"

bin=target/$target/release/$exe
llvm-readobj-18 --file-headers --coff-imports "$bin" |
  awk -v subsystem="IMAGE_SUBSYSTEM_WINDOWS_$subsystem" '
    $1 == "Machine:" && $2 == "IMAGE_FILE_MACHINE_AMD64" { amd64 = 1 }
    $1 == "Subsystem:" && $2 == subsystem { correct = 1 }
    $1 == "Name:" && tolower($2) ~ /\.dll$/ {
      print "Imports", $2
      imports++
      if (tolower($2) ~ /^(libgcc|libstdc\+\+|libwinpthread|libssp|libatomic|libgomp|vcruntime|msvcp[0-9]|msvcr[0-9]|concrt[0-9])/) {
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

if [[ $subsystem == GUI ]]; then
  # icon.rs converts the .res file to COFF with WINDRES. Check the linked
  # resource directory, including every resolution listed in the source ICO.
  images=$(od -An -tu2 -j4 -N2 assets/app-icon/openarchistudio.ico)
  llvm-readobj-18 --coff-resources "$bin" |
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
fi
