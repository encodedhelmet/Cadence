#!/usr/bin/env bash
# Builds the source and binary RPMs from the committed sources into target/rpmbuild.
# Arguments are passed to rpmbuild.
set -euo pipefail

cd "$(dirname "$0")/../.."
spec=packaging/rpm/cadence.spec
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
if ! grep -q "^Version: *$version\$" "$spec"; then
    echo "The versions in Cargo.toml and $spec differ." >&2
    exit 1
fi

top=$PWD/target/rpmbuild
work=$top/vendor
rm -rf "$work"
mkdir -p "$top/SOURCES" "$work/.cargo"
git archive --format=tar.gz --prefix="cadence-$version/" -o "$top/SOURCES/cadence-$version.tar.gz" HEAD

# Versioned directories keep the crate named "xml" from being taken for the XML files of atspi-common.
# The config that cargo prints names the directory it was given. The package needs a relative one.
cargo vendor --locked --versioned-dirs "$work/vendor" | sed "s|$work/vendor|vendor|" > "$work/.cargo/config.toml"
tar -C "$work" -czf "$top/SOURCES/cadence-$version-vendor.tar.gz" .cargo vendor
rm -rf "$work"

rpmbuild -ba --define "_topdir $top" "$@" "$spec"
find "$top/RPMS" "$top/SRPMS" -name '*.rpm'
