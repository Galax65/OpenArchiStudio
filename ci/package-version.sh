#!/usr/bin/env bash
# Keep the checkout's source version as the lower bound. Only the runner's
# workspace and its path packages in Cargo.lock get the actual build version.
set -euo pipefail

base=$(awk -F '"' '/^version = / {print $2}' Cargo.toml)
stable='^[0-9]+\.[0-9]+\.[0-9]+$'
[[ $base =~ $stable ]] || { echo "Expected a numeric workspace version" >&2; exit 1; }

case "$1" in
  next)
    latest=$(git ls-remote --tags --refs origin 'v*' |
      sed -nE 's|^.*refs/tags/v([0-9]+\.[0-9]+\.[0-9]+)$|\1|p' | sort -V | tail -1)
    version=$base
    if [[ -n $latest && $(printf '%s\n' "$latest" "$base" | sort -V | tail -1) == "$latest" ]]; then
      version="${latest%.*}.$((${latest##*.} + 1))"
    fi
    if [[ $GITHUB_EVENT_NAME == push ]]; then
      version="$version-dev.$GITHUB_RUN_NUMBER"
    fi
    echo "version=$version" >> "$GITHUB_OUTPUT"
    ;;
  apply)
    version=$2
    [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-dev\.[0-9]+)?$ ]] || exit 1
    for file in Cargo.toml Cargo.lock; do
      awk -v base="$base" -v version="$version" '
        { sub(/\r$/, "") }
        (FILENAME == "Cargo.toml" || local_package) && $0 == "version = \"" base "\"" {
          $0 = "version = \"" version "\""
        }
        { local_package = /^name = "openarchistudio(-[^"]*)?"$/; print }
      ' "$file" > "$file.tmp"
      mv "$file.tmp" "$file"
    done
    grep -Fxq "version = \"$version\"" Cargo.toml
    ;;
  *) exit 1 ;;
esac
