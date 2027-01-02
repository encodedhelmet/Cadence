%global appid com.github.encodedhelmet.Cadence

Name:           cadence
Version:        1.1.3
Release:        1%{?dist}
Summary:        Music player for the COSMIC desktop

# Cadence itself is GPL-3.0-only. The crates built into it are under permissive licenses and MPL-2.0.
License:        GPL-3.0-only
URL:            https://github.com/encodedhelmet/Cadence
Source0:        %{name}-%{version}.tar.gz
# Made by packaging/rpm/build.sh
Source1:        %{name}-%{version}-vendor.tar.gz

ExclusiveArch:  x86_64 aarch64

BuildRequires:  cargo >= 1.93
BuildRequires:  rust >= 1.93
BuildRequires:  gcc
BuildRequires:  just
BuildRequires:  desktop-file-utils
BuildRequires:  libappstream-glib
BuildRequires:  pkgconfig(gstreamer-1.0)
BuildRequires:  pkgconfig(gstreamer-pbutils-1.0)
# Used by the tests
BuildRequires:  gstreamer1-plugins-base
BuildRequires:  gstreamer1-plugins-good
BuildRequires:  pkgconfig(xkbcommon)
BuildRequires:  pkgconfig(wayland-client)

# Loaded at run time, so not found by the dependency generator
Requires:       cosmic-icon-theme
Requires:       gstreamer1-plugins-base%{?_isa}
Requires:       gstreamer1-plugins-good%{?_isa}
Requires:       hicolor-icon-theme
Requires:       libwayland-client%{?_isa}
Requires:       libwayland-egl%{?_isa}
Requires:       libxkbcommon%{?_isa}
Requires:       mesa-libEGL%{?_isa}
# AAC, ALAC, WMA, APE and other formats
Recommends:     gstreamer1-plugin-libav%{?_isa}
Recommends:     gstreamer1-plugins-bad-free%{?_isa}
Recommends:     mesa-vulkan-drivers%{?_isa}
# X11 sessions
Recommends:     libX11-xcb%{?_isa}
Recommends:     libXi%{?_isa}
Recommends:     libxkbcommon-x11%{?_isa}

%description
Cadence plays the music in your music folder, shows the metadata of each
track, and keeps playlists. It follows the theme of the COSMIC desktop.

%prep
%autosetup -a 1

%build
export RUSTFLAGS='%{build_rustflags}'
cargo build --release --frozen --offline

%install
just rootdir=%{buildroot} prefix=%{_prefix} install

%check
export RUSTFLAGS='%{build_rustflags}'
cargo test --release --frozen --offline
desktop-file-validate %{buildroot}%{_datadir}/applications/%{appid}.desktop
appstream-util validate-relax --nonet %{buildroot}%{_metainfodir}/%{appid}.metainfo.xml

%files
%license LICENSE
%doc README.md
%{_bindir}/%{name}
%{_datadir}/applications/%{appid}.desktop
%{_datadir}/icons/hicolor/scalable/apps/%{appid}.svg
%{_metainfodir}/%{appid}.metainfo.xml

%changelog
* Fri Jan 01 2027 encodedhelmet - 1.1.3-1
- Show lyrics without times in large text, with clear verses and names of sections
- Only show dots for the intro, so that they no longer appear while a note is held
- Light up words more evenly if the lyrics have bad times for them

* Thu Dec 31 2026 encodedhelmet - 1.1.2-1
- Show the volume as a percentage, and optionally ask before it gets loud
- Export the settings and playlists to a backup file, and import them again
- Keep playlists working when the home or music folder is elsewhere. Earlier versions cannot read them afterwards

* Mon Dec 28 2026 encodedhelmet - 1.1.1-1
- Select several tracks at once, to queue them, add them to a playlist or remove them together
- Drag tracks into order in playlists
- Drag playlists into order in the sidebar, or move them up and down from their menu

* Mon Dec 28 2026 encodedhelmet - 1.1.0-1
- Start without reading every music file again, only those that are new or changed
- Fix the position of the last track sometimes showing on the next one
- Fix a cover loaded for another scale replacing the right one
- Keep the permissions of the playlist file when saving it
- Refuse to import playlists that would take hours or gigabytes to read

* Sun Dec 27 2026 encodedhelmet - 1.0.2-1
- Add a button to the sidebar that creates a playlist
- Animate the lyrics more smoothly, with light that passes over the words
- Show long pauses in more lyrics, with dots that fill up

* Sun Dec 27 2026 encodedhelmet - 1.0.1-1
- Show the title, duration and other details of DSF files
- Name the codec of DSF and DFF files
- Find album artists in fields named ALBUM ARTIST
- Show the lyrics and covers in more MP3 files with damaged tags

* Sun Dec 27 2026 encodedhelmet - 1.0.0-1
- Add an Up next panel, to see, skip to, remove or reshuffle what plays next
- Switch to the folder named on the command line when Cadence is already open
- Seek with the keyboard and the mouse wheel on the seek slider
- Enable the play button on the Albums and Artists pages
- Go back past files that cannot be played with Previous
- Stay on a track that cannot be played while paused

* Sat Dec 26 2026 encodedhelmet - 0.1.6-1
- Redesign the lyrics that follow the music, with smooth scrolling
- Follow the music again by itself after scrolling through the lyrics
- Hide the markers of singers, such as v1:, in lyrics

* Sat Dec 26 2026 encodedhelmet - 0.1.5-1
- Show lyrics in time with the music, by word where they have times for words
- Look up lyrics online at LRCLIB, which can be turned off in the settings
- Seek to the exact position

* Sat Dec 26 2026 encodedhelmet - 0.1.4-1
- Rename and delete playlists from a right-click menu in the sidebar
- Fix the playlist submenu not opening on hover
- Fix the menus of songs not opening after scrolling

* Sat Dec 26 2026 encodedhelmet - 0.1.3-1
- Show covers beside songs and albums
- Separate singles from albums

* Sat Dec 26 2026 encodedhelmet - 0.1.2-1
- Export and import playlists

* Sat Dec 26 2026 encodedhelmet - 0.1.1-1
- Update to 0.1.1

* Fri Dec 25 2026 encodedhelmet - 0.1.0-1
- First package
