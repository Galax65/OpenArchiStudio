# Packages

## Build channels

Push changes to `dev`. Each push builds its tip on GitHub-hosted Windows runners. The editor and CLI build in parallel
with separate dependency caches. A packaging job extracts the portable x64 ZIP and runs both programs.
Each run keeps its artifact. Only the current branch tip updates the
[dev pre-release](https://github.com/OpenArchiStudio/OpenArchiStudio/releases/tag/dev-latest) and its SHA-256 file.
Use that page as the permanent link. The versioned filenames change. Stable clients ignore pre-releases.

After merging into `main`, push a tag such as `v0.1.0` on the release commit. Release checks that the tagged commit
belongs to `main` and uses the exact tag version for the binaries and all platform packages. It checks the tag again
before publishing. A branch merge alone never publishes a stable version. A manual run builds artifacts only.
Re-run failed jobs on the original tag to retry an interrupted release.

The preview base is the highest stable `vMAJOR.MINOR.PATCH` tag reachable from `main`, or `0.1.0` before the first tag.
The editor and CLI report a version such as `0.1.0-dev+g123456789abc`. The download uses a dot in place of the plus
sign. The runner updates the manifest and lockfile only in its checkout.

## macOS capacity

Ordinary CI and Rune UI checks run on Linux and Windows. For an on-demand Mac check, select **macOS CI** or
**macOS Rune UI** in Actions and choose **Run workflow**. These checks do not start on branch pushes or pull requests.
Stable tags and manual Release builds require the macOS tests and universal package. Dev previews use Windows only.

The first attempt requests Apple Silicon on macOS 26, the second requests Intel on macOS 26, and the third uses
Apple Silicon on macOS 15. The recovery workflow reads GitHub's job and check metadata without checking out code.
It retries at most twice, only when every failed or cancelled job has the hosted runner allocation error, no assigned
runner and no steps. A test failure or manual cancellation needs human review. If capacity stays unavailable,
retry the failed macOS job from the original run once GitHub has capacity again.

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
