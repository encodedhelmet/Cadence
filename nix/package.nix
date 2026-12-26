{
  lib,
  stdenv,
  rustPlatform,
  libcosmicAppHook,
  just,
  pkg-config,
  aws-lc,
  glib,
  gst_all_1,
}:

rustPlatform.buildRustPackage {
  pname = "cadence";
  version = (lib.importTOML ../Cargo.toml).package.version;

  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.lock
      ../Cargo.toml
      ../build.rs
      ../i18n
      ../i18n.toml
      ../justfile
      ../resources
      ../src
    ];
  };

  cargoLock = {
    lockFile = ../Cargo.lock;
    # The git dependencies are pinned by commit in Cargo.lock.
    allowBuiltinFetchGit = true;
  };

  nativeBuildInputs = [
    just
    libcosmicAppHook
    pkg-config
  ];

  buildInputs = [
    # Nixpkgs keeps the aws-lc-sys crate from building its own copy.
    aws-lc
    glib
    gst_all_1.gstreamer
    gst_all_1.gst-plugins-base
    gst_all_1.gst-plugins-good
    gst_all_1.gst-plugins-bad
    gst_all_1.gst-plugins-ugly
    gst_all_1.gst-libav
  ];

  dontUseJustBuild = true;
  dontUseJustCheck = true;

  justFlags = [
    "--set"
    "prefix"
    (placeholder "out")
    "--set"
    "cargo-target-dir"
    "target/${stdenv.hostPlatform.rust.cargoShortTarget}"
  ];

  preFixup = ''
    libcosmicAppWrapperArgs+=(--prefix GST_PLUGIN_SYSTEM_PATH_1_0 : "$GST_PLUGIN_SYSTEM_PATH_1_0")
  '';

  meta = {
    description = "Music player for the COSMIC desktop";
    homepage = "https://github.com/encodedhelmet/Cadence";
    license = lib.licenses.gpl3Only;
    mainProgram = "cadence";
    platforms = lib.platforms.linux;
  };
}
