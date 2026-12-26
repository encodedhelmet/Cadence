#!/usr/bin/env bash
# Builds the Debian package from the committed sources into target/debian.
# Arguments are passed to dpkg-buildpackage.
set -euo pipefail

cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
if [[ $(dpkg-parsechangelog -l packaging/debian/changelog -S Version) != "$version"-* ]]; then
    echo "The versions in Cargo.toml and packaging/debian/changelog differ." >&2
    exit 1
fi

# One directory for each commit, so that no file of another commit gets in
top=$PWD/target/debian
tree=$top/$(git rev-parse --short HEAD)/cadence-$version
mkdir -p "$tree"
git archive HEAD | tar -x -C "$tree" --transform 's|^packaging/debian|debian|'

cd "$tree"
dpkg-buildpackage -b -us -uc "$@"
mv ../cadence_"$version"-*.deb "$top"
find "$top" -maxdepth 1 -name '*.deb'
