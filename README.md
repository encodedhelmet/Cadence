# Cadence

A music player for the [COSMIC](https://system76.com/cosmic) desktop, written in Rust with [libcosmic](https://github.com/pop-os/libcosmic). It plays the tracks in your music folder and follows your COSMIC theme.

- Browse by song, album or artist, and search
- See each track's metadata: title, artist, album, length, genre, year, track number, codec, bitrate and more
- Create playlists, and reorder, shuffle or repeat them
- Export playlists as M3U8, M3U, PLS, XSPF or WPL files for other players
- Import playlists that other players saved in these formats, matching their tracks to your library
- Play any format that your GStreamer plugins support, including FLAC, MP3, Opus, Vorbis, AAC and WAV

Cadence never changes your music files.

## Install

Packages for each version are on the [releases page](https://github.com/encodedhelmet/Cadence/releases).

### Flatpak

The Flatpak needs the [Flathub](https://flathub.org/setup) remote for its runtime.

```sh
flatpak install --user ./cadence.flatpak
```

It can read your music folder only. To give it another folder, such as one that your music folder links to:

```sh
flatpak override --user --filesystem=/path/to/music:ro com.github.encodedhelmet.Cadence
```

### Fedora (RPM)

For Fedora 44 and later:

```sh
sudo dnf install ./cadence-*.x86_64.rpm
```

On an atomic desktop, use `rpm-ostree install ./cadence-*.x86_64.rpm` and restart.

### NixOS

Try it without installing:

```sh
nix run github:encodedhelmet/Cadence
```

To install it, add the flake to your inputs and the package to your configuration:

```nix
{
  inputs.cadence.url = "github:encodedhelmet/Cadence";

  outputs = { nixpkgs, cadence, ... }: {
    nixosConfigurations.my-host = nixpkgs.lib.nixosSystem {
      modules = [
        ./configuration.nix
        ({ pkgs, ... }: {
          environment.systemPackages = [
            cadence.packages.${pkgs.stdenv.hostPlatform.system}.default
          ];
        })
      ];
    };
  };
}
```

## Build from source

You need Rust 1.93 or later, [just](https://github.com/casey/just), a C compiler, and the development files for GStreamer, libxkbcommon and Wayland.

On Fedora:

```sh
sudo dnf install cargo just gcc gstreamer1-devel gstreamer1-plugins-base-devel \
    libxkbcommon-devel wayland-devel \
    gstreamer1-plugins-good gstreamer1-plugin-libav
```

On Debian, Ubuntu or Pop!\_OS, install Rust with [rustup](https://rustup.rs) if the packaged version is too old:

```sh
sudo apt install cargo just gcc pkg-config libgstreamer1.0-dev \
    libgstreamer-plugins-base1.0-dev libxkbcommon-dev libwayland-dev \
    gstreamer1.0-plugins-good gstreamer1.0-libav
```

Then build and install:

```sh
git clone https://github.com/encodedhelmet/Cadence.git
cd Cadence
just
sudo just install
```

`sudo just prefix=/usr/local install` installs elsewhere, and `sudo just uninstall` removes it again.

To run it without installing, use `just run`. Cadence plays your XDG music folder unless you name another one: `just run ~/other-music`.

### Build the packages

| Package | Command | Also needs |
| --- | --- | --- |
| Flatpak | `just flatpak` | `flatpak-builder`, `python3-aiohttp`, `python3-tomlkit`, and the Flathub remote |
| RPM | `just rpm` | `rpm-build`, and `sudo dnf builddep packaging/rpm/cadence.spec` |
| Nix | `nix build` | Nix with flakes enabled |

`just flatpak` also installs the result for your user. `just rpm` packages the last commit, not uncommitted changes, and writes to `target/rpmbuild`.

## Contribute

Run `just check` and `just test` before you open a pull request. GitHub Actions runs both and builds every package.

To release a version, set it in `Cargo.toml` and `packaging/rpm/cadence.spec`, merge that, then push a matching tag such as `v0.1.0`. The packages are built and attached to a new GitHub release. Built packages are never committed.

## License

[GPL-3.0-only](LICENSE)
