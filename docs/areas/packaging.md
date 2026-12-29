# Packages

## Build channels

Push changes to `dev`. Each push builds its tip on a GitHub-hosted Windows runner. The runner extracts the portable x64
ZIP and runs the editor and CLI. Each run keeps its artifact. Only the current branch tip updates the
[dev pre-release](https://github.com/OpenArchiStudio/OpenArchiStudio/releases/tag/dev-latest) and its SHA-256 file.
Use that page as the permanent link. The versioned filenames change. Stable clients ignore pre-releases.

Merge a pull request from this repository's `dev` into `main` to test and package the merged revision for all platforms.
Only after all packages pass does Release create a stable tag and publish the installers. A direct push to `main`, an
unmerged pull request and a manual Release run never publish. A manual run builds all packages as artifacts.
Re-run failed jobs on the original merge to retry an interrupted build.

The numeric workspace version in `Cargo.toml` is the minimum release version. If a stable tag already reaches it, the
next version increases the highest stable patch by one. Raise the minimum for a new minor or major series. Preview
versions append `-dev.<run number>`. The runner updates the manifest and lockfile only in its checkout.

## Platform packages

- Packages: `packaging/linux/package.sh` writes the AppImage, deb, rpm and tarball into `dist/release` (build on Ubuntu
  22.04, as CI does, so they run on its glibc and later; riscv64 is cross-built on 24.04, deb, rpm and tarball only, as the
  `linux-riscv64` job shows); `flatpak-bundle.sh` and `arch-package.sh` repackage that tarball as a Flatpak and an Arch
  package; `packaging/macos/package.sh` writes the DMG, on a Mac. After touching `packaging/`, run shellcheck on the scripts
  and actionlint on the workflow, run the Linux one through, and install the deb in a clean container. The app id is
  `local.openarchistudio.desktop` everywhere (`APP_ID`, the desktop file, AppStream, the Flatpak, the bundle); the icons come
  from `assets/app-icon/openarchistudio.svg`. Run `node packaging/icons.cjs` to refresh the desktop exports.
- The root `Cargo.toml` patches `egui-winit` to `vendor/egui-winit`, which is 0.36.2 with one line changed: the window's
  X11 `WM_CLASS` instance is the app id, not an empty string (GNOME Shell matched the empty one to any launcher with an empty
  `StartupWMClass`, Remmina's Flatpak one). Check at each release whether `egui-winit` upstream sets a non-empty instance; when
  it does, bump `egui`/`eframe`, delete `vendor/` and the `[patch.crates-io]` section, and rebuild.
- Project files (`*.arch`, `*.tarch`, `*.barch`) use `application/x-openarchistudio`, `OpenArchiStudio.Project` and
  `local.openarchistudio.desktop.project`. Objects (`*.oas`) use `application/x-openarchistudio-object`, `OpenArchiStudio.Object`
  and `local.openarchistudio.desktop.object`. Keep the MIME XML, desktop entry, AppStream, Flatpak, `openarchistudio.wxs`
  and `Info.plist.in` consistent with `openarchistudio_core::files`.
- The release workflow attaches `.deb` packages to GitHub Releases. Maintainers hosting their own signed APT repository
  can build and test it separately with `packaging/linux/apt-repo.sh` and `packaging/linux/apt-repo-check.sh`.
- [Assistant credentials](assistant.md) use the signed-in user's system store or a personal passphrase.
  Builds need no shared credential. Linux packages depend on the D-Bus client library and use a running Secret Service
  when available. The Flatpak sandbox does not grant access to the host's whole keyring.
- Every package ships the licences, `NOTICE` and the interface fonts' two `OFL.txt` (the OFL asks for its text with each copy of
  the fonts, which the desktop's executable holds): `copy_docs` in `packaging/env.sh` puts them in the Linux packages (the AppImage
  too), the macOS app's `Contents/Resources` and the command line's zip, and `openarchistudio.wxs` and `portable.ps1` do the same on
  Windows, under `fonts/ibm-plex-sans` and `fonts/ibm-plex-mono` beside `NOTICE`. A new package adds its copy to
  `every_package_ships_the_notice_and_the_licence_of_the_fonts` (`crates/ui-egui/src/tests/fonts.rs`). A new font goes in `NOTICE` too.
