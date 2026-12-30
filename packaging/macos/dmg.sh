#!/usr/bin/env bash
# Linux release runner, Go 1.26 and Ubuntu's 7zip. The caller has already
# signed the universal bundle. The updater copies it from the volume root.
set -euo pipefail

fail() { printf 'dmg: %s\n' "$*" >&2; exit 1; }
[[ $# == 2 && $1 == /*.app && $2 == /*.dmg ]] ||
  fail "usage: $0 /path/to/OpenArchiStudio.app /path/to/output.dmg"
app=$(realpath -e -- "$1")
parent=$(realpath -e -- "$(dirname -- "$2")")
[[ -d $parent && $parent != "$app" && $parent != "$app/"* ]] ||
  fail "the output directory must be outside the app"
program=Contents/MacOS/OpenArchiStudio
[[ -f $app/$program && -x $app/$program && -s $app/Contents/Info.plist &&
   -s $app/Contents/_CodeSignature/CodeResources ]] ||
  fail "expected a signed OpenArchiStudio.app with an executable"

umask 022
work=$(mktemp -d -- "$parent/.oas-dmg.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT

# Use the upstream mkdmg CLI. Pin the module and its two dependencies to
# their Go checksum database hashes, including each module manifest.
# https://github.com/JetBrains/go-dmg-writer/tree/48284c0071ae40dbd2770ed68a40ffcfee53cde2
(
  cd "$work"
  cat > go.mod <<'EOF'
module local.openarchistudio/packaging

go 1.26.0

require github.com/jetbrains/go-dmg-writer v0.0.0-20260914114223-48284c0071ae

require (
    golang.org/x/sys v0.48.0 // indirect
    golang.org/x/text v0.41.0 // indirect
)
EOF
  cat > go.sum <<'EOF'
github.com/jetbrains/go-dmg-writer v0.0.0-20260914114223-48284c0071ae h1:XpbbIE/eqEL2j8hQEntUv8lLn+61DM81shSrtHno9F0=
github.com/jetbrains/go-dmg-writer v0.0.0-20260914114223-48284c0071ae/go.mod h1:L9d6BYhDJeqPS1PYgefpIj+oiieMd+gA3HeGW6td2Nc=
golang.org/x/sys v0.48.0 h1:bbX/i/6MgT9BVLM9RT1thmxL04yeTAhbEz4SyadbXoo=
golang.org/x/sys v0.48.0/go.mod h1:hNLxWAXmnKAxqDtdwIYC4bM9oQPEecfsnNMuSxOs3og=
golang.org/x/text v0.41.0 h1:vz/seA0lnX87Othu2f/0L24RcgrXD9/YFTSuGjj3rH8=
golang.org/x/text v0.41.0/go.mod h1:jvf1O8ajNzZqhSrQBPbutR/EB83Cc0CFrezNQIwbb5M=
EOF
  GOWORK=off GOTOOLCHAIN=local CGO_ENABLED=0 GOOS=linux go build -mod=readonly -trimpath \
    -o mkdmg github.com/jetbrains/go-dmg-writer/examples/mkdmg
)

# Only copy the signed files, symlinks, times and access modes. In
# particular, don't add Finder metadata to any file in the bundle.
mkdir "$work/stage"
cp -RP --preserve=mode,timestamps -- "$app" "$work/stage/OpenArchiStudio.app"
ln -s /Applications "$work/stage/Applications"
image="$work/image.dmg"
"$work/mkdmg" -src "$work/stage" -out "$image" -name OpenArchiStudio -mode udzo

# Decode the UDIF container and its single HFSX volume independently. No
# privileged mount or extraction of the absolute Applications link.
seven=$(command -v 7zz || command -v 7z)
"$seven" x -tdmg -so "$image" > "$work/volume.hfs"
"$seven" x -thfs -y -o"$work/readback" '-xr!Applications' "$work/volume.hfs"
root="$work/readback"
if [[ -d $root/OpenArchiStudio ]]; then
  root="$root/OpenArchiStudio"
fi
copy="$root/OpenArchiStudio.app"
[[ -x $copy/$program ]] || fail "the disk image lost the executable"
diff -qr --no-dereference -- "$app" "$copy"
modes() { (cd "$1" && find . -printf '%m %P\0' | LC_ALL=C sort -z); }
modes "$app" > "$work/original.modes"
modes "$copy" > "$work/extracted.modes"
cmp "$work/original.modes" "$work/extracted.modes" || fail "the disk image changed file permissions"

# Replace a previous artifact only after the whole bundle compares equal.
mv -fT -- "$image" "$2"
