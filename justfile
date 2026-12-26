name := 'cadence'
appid := 'com.github.encodedhelmet.Cadence'

# Root of the file system to install into, for packagers.
rootdir := ''
prefix := '/usr'
# Where cargo puts build output, including the target triple if one is used.
cargo-target-dir := env('CARGO_TARGET_DIR', 'target')

base-dir := absolute_path(clean(rootdir / prefix))
bin-dst := base-dir / 'bin' / name
desktop-dst := base-dir / 'share' / 'applications' / appid + '.desktop'
metainfo-dst := base-dir / 'share' / 'metainfo' / appid + '.metainfo.xml'
icon-dst := base-dir / 'share' / 'icons' / 'hicolor' / 'scalable' / 'apps' / appid + '.svg'

arch-dir := justfile_directory() / 'target' / 'arch'

# Newer revisions of the generator are at github.com/flatpak/flatpak-builder-tools
flatpak-generator-rev := '9d86d336a39b9af38b86f114b6ce5820fe260f91'

# Build with optimisations
default: build-release

build-debug *args:
    cargo build {{ args }}

build-release *args: (build-debug '--release' args)

run *args:
    cargo run --release -- {{ args }}

# Check formatting and lints
check:
    cargo fmt --check
    cargo clippy --all-targets --locked -- -D warnings

test *args:
    cargo test {{ args }}

# Install a release build
install:
    install -Dm0755 {{ quote(cargo-target-dir / 'release' / name) }} {{ quote(bin-dst) }}
    install -Dm0644 target/xdgen/app.desktop {{ quote(desktop-dst) }}
    install -Dm0644 target/xdgen/app.metainfo.xml {{ quote(metainfo-dst) }}
    install -Dm0644 resources/icons/hicolor/scalable/apps/icon.svg {{ quote(icon-dst) }}

uninstall:
    rm -f {{ quote(bin-dst) }} {{ quote(desktop-dst) }} {{ quote(metainfo-dst) }} {{ quote(icon-dst) }}

# Write the list of crates that the offline Flatpak build downloads
flatpak-sources:
    mkdir -p target
    curl -fsSL --retry 5 --retry-all-errors -o target/flatpak-cargo-generator.py https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/{{ flatpak-generator-rev }}/cargo/flatpak-cargo-generator.py
    python3 target/flatpak-cargo-generator.py Cargo.lock -o packaging/flatpak/cargo-sources.json

# Build the Flatpak and install it for the current user
flatpak: flatpak-sources
    flatpak-builder --user --install --force-clean --install-deps-from=flathub build-dir packaging/flatpak/{{ appid }}.json

# Build the source and binary RPMs into target/rpmbuild
rpm:
    packaging/rpm/build.sh

# Build the Debian package into target/debian
deb:
    packaging/debian/build.sh

# Build the Arch Linux package into target/arch. Arguments are passed to makepkg.
arch *args:
    cd packaging/arch && BUILDDIR={{ quote(arch-dir / 'build') }} SRCDEST={{ quote(arch-dir / 'sources') }} PKGDEST={{ quote(arch-dir) }} makepkg --force {{ args }}
