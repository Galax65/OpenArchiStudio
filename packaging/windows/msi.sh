#!/usr/bin/env bash
# Build the Windows installer on Linux with Docker (amd64) and msitools.
# bash packaging/windows/msi.sh VERSION BIN_DIR [REBUILT_MSI]
set -Eeuo pipefail
trap 'echo "MSI packaging failed at line $LINENO" >&2' ERR

version=${1:-${VERSION:?expected VERSION}}
bin=${2:-${BIN_DIR:?expected BIN_DIR}}
rebuilt=${3:-}
[[ $# -le 3 && $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || {
    echo 'Usage: msi.sh MAJOR.MINOR.PATCH[-PRERELEASE] BIN_DIR [REBUILT_MSI]' >&2
    exit 2
}
root=$(cd "$(dirname "$0")/../.." && pwd)
release="$root/dist/release/openarchistudio-$version-windows-x64.msi"
product_version=${version%%-*}
packages=(installer)
if [[ -n $rebuilt ]]; then
    [[ $rebuilt == *.msi && $(realpath -m "$rebuilt") != "$release" ]]
    packages+=(rebuilt)
fi

# WiX 5.0.2 and WixToolset.UI.wixext 5.0.2. The image index includes provenance
# for github.com/jkroepke/docker-wixtoolset at 12c3d8590efc163c7b5e9d0e83dba24b521b410b.
image=docker.io/jkroepke/wixtoolset@sha256:4afd7ef06edcd2d20de920d909c9352c5f0757eddc58a58d8d875c1c585615b9
mkdir -p "$root/target"
work=$(mktemp -d "$root/target/windows-msi.XXXXXXXX")
container=
cleanup() {
    if [[ -n $container ]]; then docker rm -f "$container" >/dev/null || true; fi
    rm -rf -- "$work"
}
trap cleanup EXIT

# Keep the checkout, credentials and output directory out of the container.
input=$work/input
install -Dm644 "$bin/OpenArchiStudio.exe" "$input/bin/OpenArchiStudio.exe"
install -Dm644 "$bin/openarchistudio-cli.exe" "$input/bin/openarchistudio-cli.exe"
for f in packaging/windows/openarchistudio.wxs assets/app-icon/openarchistudio.ico \
         LICENSE-APACHE LICENSE-MIT NOTICE assets/fonts/ibm-plex-{sans,mono}/OFL.txt; do
    install -Dm644 "$root/$f" "$input/$f"
done

# Wine's FCI supports MSZIP, not the LZX requested by WiX's "high"
# (Wine bug 56558). Adjust only the staged MediaTemplate. Keep this payload
# in one embedded cabinet instead of building several in parallel.
source_wxs=$input/packaging/windows/openarchistudio.wxs
sed -i '/<MediaTemplate /s/CompressionLevel="high"/CompressionLevel="mszip" MaximumUncompressedMediaSize="1024"/' "$source_wxs"
grep -q '<MediaTemplate .*CompressionLevel="mszip" MaximumUncompressedMediaSize="1024"' "$source_wxs"

# Use the same WiX source and UI as the native build. A second invocation
# generates a fresh ProductCode to exercise same-version upgrades.
# shellcheck disable=SC2016
container=$(docker create --platform linux/amd64 --network none --workdir /home/wix \
    --mount "type=bind,source=$input,target=/payload,readonly" \
    --env "product_version=$product_version" "$image" bash -euc '
        mkdir build
        cd build
        cp -R /payload/. .
        for package in "$@"; do
            wix build packaging/windows/openarchistudio.wxs -arch x64 \
                -ext WixToolset.UI.wixext -d "Version=$product_version" \
                -d BinDir=bin -o "$package.msi"
        done
    ' bash "${packages[@]}")
docker start --attach "$container"
[[ $(docker inspect --format '{{.State.ExitCode}}' "$container") == 0 ]]

property() {
    awk -F '\t' -v key="$1" '$1 == key { print $2 }' "$out/Property"
}
for package in "${packages[@]}"; do
    out=$work/$package
    mkdir -p "$out/files"
    msi=$out/$package.msi
    docker cp "$container:/home/wix/build/$package.msi" "$msi"
    for table in Property Upgrade InstallExecuteSequence Dialog Extension Registry Shortcut; do
        msiinfo export "$msi" "$table" | tr -d '\r' > "$out/$table"
    done
    [[ $(property ProductVersion) == "$product_version" ]]
    [[ $(property UpgradeCode) == '{346B0386-68AE-4A4D-89F8-60E6366802DC}' ]]
    [[ $(property WIXUI_INSTALLDIR) == INSTALLFOLDER ]]
    code=$(property ProductCode)
    [[ -n $code && $code != "${first_code:-}" ]]
    first_code=$code
    grep -q 'WIX_UPGRADE_DETECTED' "$out/Upgrade"
    grep -q 'WIX_DOWNGRADE_DETECTED' "$out/Upgrade"
    grep -q '^RemoveExistingProducts\b' "$out/InstallExecuteSequence"
    grep -q '^ShortcutsDlg\b' "$out/Dialog"
    grep -q '^StartMenuShortcut\b' "$out/Shortcut"
    grep -q '^DesktopShortcut\b' "$out/Shortcut"
    grep -Fq 'Software\Classes\.ifc\OpenWithProgids' "$out/Registry"
    for ext in arch tarch barch oas; do grep -q "^$ext"$'\t' "$out/Extension"; done

    msiextract -C "$out/files" "$msi" >/dev/null
    folder=$(find "$out/files" -type f -name OpenArchiStudio.exe -printf '%h\n')
    [[ -n $folder ]]
    for f in OpenArchiStudio.exe openarchistudio-cli.exe; do cmp "$input/bin/$f" "$folder/$f"; done
    for f in LICENSE-APACHE LICENSE-MIT NOTICE; do cmp "$input/$f" "$folder/$f"; done
    for f in fonts/ibm-plex-{sans,mono}/OFL.txt; do cmp "$input/assets/$f" "$folder/$f"; done
done
install -Dm644 "$work/installer/installer.msi" "$release"
if [[ -n $rebuilt ]]; then install -Dm644 "$work/rebuilt/rebuilt.msi" "$rebuilt"; fi
