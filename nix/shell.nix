{
  mkShell,
  cadence,
  cargo,
  clippy,
  cosmic-icons,
  rust-analyzer,
  rustPlatform,
  rustc,
  rustfmt,
  desktop-file-utils,
  appstream-glib,
}:

mkShell {
  # The libraries, GStreamer plugins and build tools of the package.
  inputsFrom = [ cadence ];

  packages = [
    cargo
    clippy
    rust-analyzer
    rustc
    rustfmt
    # These validate the desktop entry and metainfo, as CI does.
    appstream-glib
    desktop-file-utils
  ];

  # Where rust-analyzer finds the standard library.
  env.RUST_SRC_PATH = rustPlatform.rustLibSrc;

  shellHook = ''
    # libcosmic loads these libraries at run time, so they have to be linked by force.
    libcosmicAppLinkerArgsHook
    # A build outside the package is not wrapped, so it finds the icons through this.
    export XDG_DATA_DIRS="''${XDG_DATA_DIRS:-/usr/local/share:/usr/share}:${cosmic-icons}/share"
  '';
}
