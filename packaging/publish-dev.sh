#!/usr/bin/env bash
# Publish only the matched set from this run. Keep unrelated attachments.
set -euo pipefail

case "$GITHUB_REF" in
  refs/heads/dev|refs/heads/bimcraft) channel=${GITHUB_REF#refs/heads/} ;;
  *) echo "Unexpected preview ref: $GITHUB_REF" >&2; exit 1 ;;
esac
[[ $VERSION == *-"$channel"+g"$(git rev-parse --short=12 HEAD)" ]]
cd dist
tag="$channel-latest"
repo="repos/$GITHUB_REPOSITORY"
export GH_REPO="$GITHUB_REPOSITORY"
title="OpenArchiStudio $VERSION"
notes="Development build from $GITHUB_SHA. Extract the Windows x64 ZIP and run OpenArchiStudio.exe. For Linux x86_64, make the AppImage executable or extract the tarball. For macOS on Apple Silicon and Intel, use the universal DMG and the separate CLI ZIP. The Mac app is signed ad hoc and has no Apple notarization. This preview is outside the stable update channel."

files=()
for suffix in "$VERSION-windows-x64-portable.zip" "$VERSION-linux-x86_64.AppImage" \
              "$VERSION-linux-x86_64.tar.gz" "$VERSION-macos-universal.dmg" "cli-$VERSION-macos-universal.zip"; do
  src="openarchistudio-$suffix"
  dst=${src/+/.}
  test -s "$src"
  mv -- "$src" "$dst"
  sha256sum "$dst" > "$dst.sha256"
  files+=("$dst" "$dst.sha256")
done

current() {
  if [[ $(gh api "$repo/git/ref/heads/$channel" --jq .object.sha) != "$GITHUB_SHA" ]]; then
    echo "A newer commit is on $channel. Keeping this run's artifacts only."
    exit 0
  fi
}
current
if gh release view "$tag" > /dev/null 2>&1; then
  test "$(gh release view "$tag" --json isPrerelease --jq .isPrerelease)" = true
  gh release upload "$tag" "${files[@]}" --clobber
else
  gh release create "$tag" "${files[@]}" --target "$GITHUB_SHA" \
    --title "$title" --notes "$notes" --prerelease --latest=false
fi

assets=$(gh api "$repo/releases/tags/$tag" --jq .assets)
for f in "${files[@]}"; do
  sum=$(sha256sum "$f")
  jq -e --arg name "$f" --arg digest "sha256:${sum%% *}" \
    'any(.[]; .name == $name and .state == "uploaded" and .digest == $digest)' <<< "$assets" >/dev/null
done
current
gh api -X PATCH "$repo/git/refs/tags/$tag" -f sha="$GITHUB_SHA" -F force=true --silent
gh release edit "$tag" --title "$title" --notes "$notes" --prerelease --latest=false

# Remove old files only after all replacement assets have been verified.
pattern='^openarchistudio-(cli-)?[0-9]+\.[0-9]+\.[0-9]+-'"$channel"'\.g[0-9a-f]{12,40}-(windows-x64-portable\.zip|linux-x86_64\.(AppImage|tar\.gz)|macos-universal\.(zip|dmg))(\.sha256)?$'
while read -r old; do
  [[ $old =~ $pattern ]] || continue
  for f in "${files[@]}"; do
    if [[ $old == "$f" ]]; then continue 2; fi
  done
  gh release delete-asset "$tag" "$old" --yes
done < <(jq -r '.[].name' <<< "$assets")
