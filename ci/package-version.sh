#!/usr/bin/env bash
# Set the version only in the runner's checkout. Keep the lockfile pinned.
set -euo pipefail

base=$(awk -F '"' '/^version = / {print $2}' Cargo.toml)
part='(0|[1-9][0-9]*)'
number="$part\\.$part\\.$part"
stable="^$number$"
[[ $base =~ $stable ]] || { echo "Expected a numeric workspace version" >&2; exit 1; }

case "$1" in
  next)
    if [[ $GITHUB_REF == refs/tags/* ]]; then
      version=${GITHUB_REF#refs/tags/v}
      [[ $version =~ $stable ]] || { echo "Use a vMAJOR.MINOR.PATCH tag" >&2; exit 1; }
      [[ $(git rev-parse "$GITHUB_REF^{commit}") == "$(git rev-parse HEAD)" ]] || exit 1
      git merge-base --is-ancestor HEAD origin/main || { echo "Tag is outside main" >&2; exit 1; }
    else
      # Main can have a release merge commit that isn't on dev yet.
      # Only use stable tags reachable from main, never dev-latest or an RC.
      tags=$(git tag --merged origin/main --sort=-version:refname --list 'v*')
      # Before the first stable tag, use the OpenArchiStudio workspace version.
      version=$base
      while read -r tag; do
        if [[ ${tag#v} =~ $stable ]]; then
          version=${tag#v}
          break
        fi
      done <<< "$tags"
      if [[ $GITHUB_EVENT_NAME == push && $GITHUB_REF =~ ^refs/heads/(dev|bimcraft)$ ]]; then
        version="$version-${BASH_REMATCH[1]}+g$(git rev-parse --short=12 HEAD)"
      fi
    fi
    echo "version=$version" >> "$GITHUB_OUTPUT"
    echo "commit=$(git rev-parse HEAD)" >> "$GITHUB_OUTPUT"
    ;;
  apply)
    version=$2
    build="^$number(-(dev|bimcraft)\\+g[0-9a-f]{12,40})?$"
    [[ $version =~ $build ]] || exit 1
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
