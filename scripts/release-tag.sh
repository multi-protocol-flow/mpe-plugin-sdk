#!/usr/bin/env bash
# Compute the next release tag and prepare the version bump, if any.
#
# - The version in Cargo.toml has no tag yet (e.g. bumped in the merged PR):
#   tag it as-is; no commit is made.
# - The version in Cargo.toml is already tagged: patch-bump Cargo.toml,
#   commit the bump, then tag the new version.
#
# Prints the new tag (e.g. `v0.1.1`) on stdout. Run from anywhere in the
# repo; requires git user.name / user.email to be configured when a commit
# is needed (the release workflow sets a bot identity first).
set -euo pipefail

cd "$(dirname "$0")/.."

version="$(sed -n 's/^version = "\([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\)"$/\1/p' Cargo.toml | head -n 1)"
if [[ -z "$version" ]]; then
  echo "release-tag: could not read version from Cargo.toml" >&2
  exit 1
fi

if git rev-parse -q --verify "refs/tags/v${version}" >/dev/null; then
  # Current version already tagged → patch bump.
  major="${version%%.*}"
  rest="${version#*.}"
  minor="${rest%%.*}"
  patch="${rest#*.}"
  if [[ "$patch" == *"."* ]]; then
    echo "release-tag: unexpected version shape: $version" >&2
    exit 1
  fi
  new_version="${major}.${minor}.$((patch + 1))"
  sed -i "s/^version = \"${version}\"$/version = \"${new_version}\"/" Cargo.toml
  git add Cargo.toml
  git commit -m "chore: bump version to ${new_version}"
  version="$new_version"
fi

git tag "v${version}"
echo "v${version}"
