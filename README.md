# Cadence

A music player for the [COSMIC](https://system76.com/cosmic) desktop, written in Rust with [libcosmic](https://github.com/pop-os/libcosmic). It plays the tracks in your music folder and follows your COSMIC theme.

[Install](#install) · [Use](#use) · [Build from source](#build-from-source) · [Contribute](#contribute) · [License](#license)

## Features

- **Library:** browse songs, albums, singles and artists, sort the songs, and search. Albums and singles have separate sections.
- **Covers:** see them beside songs and albums, taken from the tags or from an image in the same folder.
- **Playback:** line up tracks in a queue, shuffle them, and repeat one or all. “Up next” shows what is coming, from any page: skip ahead to a track, reshuffle the rest or remove what you do not want.
- **Volume:** see it as a percentage. If you turn on the warning in the settings, Cadence asks before you raise the volume above a limit, 60% unless you change it.
- **Lyrics:** read along in time with the music, word by word where the lyrics have times for words. Dots count down the intro and the long pauses that the lyrics mark. They come from your files or are looked up online.
- **Playlists:** create, import and export them. Drag them into order in the sidebar, and drag the tracks within them. Cadence reads and writes M3U8, M3U, PLS, XSPF and WPL files, and matches imported tracks to your library.
- **Backup:** export your settings and playlists to a file, and import it on this or another computer.
- **Selection:** select several tracks to queue them, add them to a playlist or remove them together.
- **Track details:** see the tags, codec, bitrate, sample rate, file location and more.
- **Formats:** play FLAC, MP3, Opus, Vorbis, AAC, WAV and others, depending on your GStreamer plugins.

Cadence never changes your music files.

It does not support media keys (MPRIS), and there can be a short gap between tracks.

## Install

| Distribution | Use |
| --- | --- |
| Fedora 44 and later | [RPM](#fedora) |
| Debian 13, Ubuntu 24.04, and later | [.deb](#debian-and-ubuntu) |
| Pop!\_OS 24.04, Linux Mint 22, LMDE 7, Zorin OS 18, elementary OS 8, KDE neon | [.deb](#debian-and-ubuntu) |
| Arch Linux, EndeavourOS, CachyOS | [pacman package](#arch-linux) |
| NixOS | [Nix flake](#nixos) |
| Fedora Silverblue, Kinoite and COSMIC Atomic, Bazzite, Bluefin, Aurora | [Flatpak](#flatpak) |
| Manjaro, SteamOS, openSUSE, RHEL, AlmaLinux, Rocky Linux, CentOS Stream, Gentoo, Void, Alpine, Solus | [Flatpak](#flatpak) |
| Any other, or an older version of one above | [Flatpak](#flatpak) |

The packages are tested on Fedora 44, Debian 13, Ubuntu 24.04 and Arch Linux only. The other distributions listed for the `.deb` and pacman packages are based on these.

The files are on the [latest release](https://github.com/encodedhelmet/Cadence/releases/latest) page, and are for x86-64. Run the commands below in the folder that you downloaded the file to. Cadence does not update itself: to update, download the new file and install it in the same way.

### Fedora

Download the `.rpm` file, then:

```sh
sudo dnf install ./cadence-*.x86_64.rpm
```

On an atomic desktop, the [Flatpak](#flatpak) is simpler. To layer the RPM instead, run `rpm-ostree install ./cadence-*.x86_64.rpm` and restart.

The RPM does not install on openSUSE, which has no `cosmic-icon-theme` package.

### Debian and Ubuntu

Download the `.deb` file, then:

```sh
sudo apt install ./cadence_*_amd64.deb
```

### Arch Linux

Download the `.pkg.tar.zst` file, then:

```sh
sudo pacman -Syu
sudo pacman -U ./cadence-*-x86_64.pkg.tar.zst
```

For AAC, ALAC, WMA and other formats, also install `gst-libav`.

### NixOS

With flakes enabled, try it without installing:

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

Nix builds Cadence from source.

### Flatpak

This works on any distribution that has Flatpak. If yours does not have it yet, install it first:

| Distribution | Command |
| --- | --- |
| Debian, Ubuntu | `sudo apt install flatpak` |
| openSUSE | `sudo zypper install flatpak` |
| RHEL, AlmaLinux, Rocky Linux, CentOS Stream | `sudo dnf install flatpak` |
| Gentoo | `sudo emerge --ask sys-apps/flatpak` |
| Void | `sudo xbps-install -S flatpak` |
| Alpine | `doas apk add flatpak` |
| Solus | `sudo eopkg install flatpak` |
| Any other | See [Flathub's setup guide](https://flathub.org/setup) |

Restart after installing Flatpak. Then add Flathub, which provides the runtime, and install Cadence:

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
curl -LO https://github.com/encodedhelmet/Cadence/releases/latest/download/cadence.flatpak
flatpak install --user --or-update ./cadence.flatpak
```

To update, run the last two commands again.

The Flatpak can read only your music folder. If that folder links to another one, give Cadence access to it:

```sh
flatpak override --user --filesystem=/path/to/music:ro com.github.encodedhelmet.Cadence
```

## Use

Open Cadence from your app library. It lists the music in your XDG music folder, usually `~/Music`, and in the folders inside it. Each time it starts, it finds the files that were added, changed or deleted, and opens only those that are new or changed. While Cadence is open, press the **Scan for music** button in the header after you add files. That reads every file again.

To create a playlist, choose **New playlist…** in the sidebar. To rename or delete one, right-click it there. To arrange them, drag them up or down, or use **Move up** and **Move down** in the same menu.

To select tracks, hold <kbd>Ctrl</kbd> and click them, or hold <kbd>Shift</kbd> and click to select all from the last clicked track to this one. With both keys, that range is added to the selection. <kbd>Ctrl</kbd>+<kbd>A</kbd> selects the whole list, and <kbd>Escape</kbd> clears the selection. The bar below the list, and the menu of any selected track, act on all of them. A click without these keys plays the track.

To arrange a playlist, drag its tracks up or down. A line shows where they will land, and the list scrolls when you get near its edges. Dragging a selected track moves all selected ones. <kbd>Escape</kbd> cancels. **Move up** and **Move down** in the menu of a track do the same step by step. Neither works while you search.

To back up your settings and playlists, or take them to another computer, open **Settings** and choose **Export…** under **Backup**. To bring them back, choose **Import…** there. Playlists are added to those you have, and your settings are replaced, though the volume is never raised.

Your music is not in the backup, so copy that yourself. Playlists remember where songs are within your music folder, or else within your home folder, so they still work if either folder moves. The songs have to keep their places inside it.

To play another folder, name it on the command line:

```sh
cadence ~/other-music
```

If Cadence is already open, it switches to that folder, and the music goes on.

With the Flatpak, give it [access to the folder](#flatpak) first, then use `flatpak run com.github.encodedhelmet.Cadence ~/other-music`.

## Build from source

You need Rust 1.93 or later, [just](https://github.com/casey/just), a C compiler, and the development files for GStreamer, libxkbcommon and Wayland.

On Fedora:

```sh
sudo dnf install git cargo just gcc gstreamer1-devel gstreamer1-plugins-base-devel \
    libxkbcommon-devel wayland-devel cosmic-icon-theme \
    gstreamer1-plugins-good gstreamer1-plugin-libav
```

On Debian 13, Ubuntu 24.04 or Pop!\_OS 24.04, whose own Rust is too old, `rustup` provides a newer one:

```sh
sudo apt install git rustup just gcc pkg-config libgstreamer1.0-dev \
    libgstreamer-plugins-base1.0-dev libxkbcommon-dev libwayland-dev \
    gstreamer1.0-plugins-good gstreamer1.0-libav
rustup default stable
```

Debian and Ubuntu do not package the COSMIC icon theme, so a plain build has no button icons there. [Build the `.deb`](#build-the-packages) instead, which includes them.

On NixOS, or anywhere else with Nix and flakes enabled, the [development shell](#development-shell) has all of this.

Then build and install, except on NixOS, where you [add the flake](#nixos) instead:

```sh
git clone https://github.com/encodedhelmet/Cadence.git
cd Cadence
just
sudo just install
```

This installs to `/usr`. For another place, use `sudo just prefix=/usr/local install`. To uninstall, run `sudo just uninstall` with the same `prefix`.

To run Cadence without installing it, use `just run`, or `just run ~/other-music` for another folder.

### Build the packages

| Package | Command | Needs | Output |
| --- | --- | --- | --- |
| Flatpak | `just flatpak` | `flatpak-builder`, `python3-aiohttp`, `python3-tomlkit`, and the Flathub remote | Installed for your user |
| RPM | `just rpm` | `rpm-build`, `dnf5-plugins`, and `sudo dnf builddep packaging/rpm/cadence.spec` | `target/rpmbuild` |
| Debian | `just deb` | `sudo apt build-dep ./packaging`, and Rust 1.93 or later | `target/debian` |
| Arch Linux | `just arch --syncdeps` | `base-devel` and `git` | `target/arch` |
| Nix | `nix build` | Nix with flakes enabled | `result` |

`just rpm`, `just deb` and `just arch` package the last commit, without uncommitted changes.

A `.deb` or RPM runs on the release that it was built on and on later ones. The released `.deb` is built on Ubuntu 24.04, and the RPM on Fedora 44.

## Contribute

### Development shell

With Nix and flakes enabled, this opens a shell with Rust, just, rust-analyzer and the libraries:

```sh
nix develop
```

To run a single command in it, use `nix develop -c just run`, for example.

### Check your changes

Run `just check` and `just test` before you open a pull request. GitHub Actions runs both and builds every package.

### Release a version

1. Set the version in `Cargo.toml`, `packaging/rpm/cadence.spec`, `packaging/debian/changelog` and `packaging/arch/PKGBUILD`. The builds fail if these differ. Describe what is new in the changelogs of the RPM and Debian packages.
2. Run `cargo check` to update `Cargo.lock`.
3. Open a pull request, and merge it once every check has passed.
4. Tag the merge commit with `v` followed by the version, and push the tag:

   ```sh
   git switch main
   git pull
   git tag v1.2.3
   git push origin v1.2.3
   ```

Merging alone does not publish anything. The tag makes GitHub Actions build the packages again and attach them to a new release, which takes 20 to 30 minutes. There is no file for NixOS, which uses the flake.

## License

[GPL-3.0-only](LICENSE)
