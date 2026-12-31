# Packages

## Build channels

The [Release workflow](../../.github/workflows/release.yml) builds the egui editor and CLI on GitHub-hosted Linux
runners for all three platforms. Pushes to `dev` publish the normal development preview with the pinned BIMCraft
libraries. Pushes to `bimcraft` publish a separate experimental preview.
The [development preview](https://github.com/OpenArchiStudio/OpenArchiStudio/releases/tag/dev-latest) and the
[BIMCraft integration preview](https://github.com/OpenArchiStudio/OpenArchiStudio/releases/tag/bimcraft-latest) each contain the Windows x64
portable ZIP, Linux x86_64 AppImage and tarball, and the universal macOS DMG and CLI ZIP. Each download has a SHA-256 file.
The workflow checks every uploaded digest before moving the tag and retiring the older packages. Only the current tip of
the corresponding branch can replace its preview. Stable clients ignore pre-releases.

After merging into `main`, push a tag such as `v0.1.0` on the release commit. Release checks that the tagged commit
belongs to `main` and uses the exact tag version for the binaries and all platform packages. It checks the tag again
before publishing. A branch merge alone never publishes a stable version. A manual run builds artifacts only.
Re-run failed jobs on the original tag to retry an interrupted release.

The preview base is the highest stable `vMAJOR.MINOR.PATCH` tag reachable from OpenArchiStudio's `main`.
Before the first stable tag, it comes from `[workspace.package].version` in the root [Cargo.toml](../../Cargo.toml).
The editor and CLI report a version such as `0.1.0-dev+g123456789abc` or `0.1.0-bimcraft+g123456789abc`. The download uses a dot in place of the plus
sign. [Version stamping](../../ci/package-version.sh) changes OpenArchiStudio packages in the runner's checkout.
BIMCraft keeps its own version and revision. Its tags never determine the version of OpenArchiStudio.

## Checking a development build

Pushes to `dev` start Release. The regular [CI workflow](../../.github/workflows/ci.yml) runs on pull requests and
pushes to `main`. To test the development branch, run `gh workflow run ci.yml --ref dev` with the default inputs.
For an [engine trial](../bimcraft.md), specify `bimcraft_revision` instead. A trial affects only that CI run.

Check the commit shown in each run against the head of `dev` and the `dev-latest` tag. Check the five packages
against their SHA-256 files and the commit suffix in the filenames. The Windows ZIP contains both programs.
Run `OpenArchiStudio.exe --version` and `openarchistudio-cli.exe --version` from the extracted directory.

## macOS capacity

Ordinary CI and Rune UI checks run on Linux and Windows. For an on-demand Mac check, select **macOS CI** or
**macOS Rune UI** in Actions and choose **Run workflow**. These checks do not start on branch pushes or pull requests.
Stable tags also run native macOS tests. Package compilation for every release channel runs on Linux.
Windows runs the unpacked editor and CLI and checks MSI install, upgrade and removal when an installer was built.

The first attempt requests Apple Silicon on macOS 26, the second requests Intel on macOS 26, and the third uses
Apple Silicon on macOS 15. The recovery workflow reads GitHub's job and check metadata without checking out code.
It retries at most twice, only when every failed or cancelled job has the hosted runner allocation error, no assigned
runner and no steps. A test failure or manual cancellation needs human review. If capacity stays unavailable,
retry the failed macOS job from the original run once GitHub has capacity again.

## Cross-compilation

- Windows binaries use Rust's `x86_64-pc-windows-gnullvm` target with LLVM-MinGW and the Windows Universal C Runtime.
  `packaging/windows/cross-build.sh` checks the PE architecture, subsystem, runtime DLLs and icon resources.
  `portable.ps1` makes the ZIP with PowerShell on Ubuntu and accepts `-Archive` to check the downloaded ZIP on Windows.
  The installer uses the same WiX source and UI as a local Windows build, with MSZIP compression for Wine.
- The two macOS jobs each use a pinned cargo-portable with Clang and Darwin link stubs. They audit library imports against
  the deployment target in Info.plist. Linux combines the arm64 and x86_64 executables with llvm-lipo, signs the app
  and CLI ad hoc with rcodesign, and verifies the HFSX disk image by extracting it and comparing files and permissions.
  This check cannot establish that Gatekeeper will accept an app. The preview has no Apple notarization.
  For stable tags with an Apple certificate, a Mac signs the already compiled executables and uses the configured Apple
  credentials for notarization. Only those final packages go to the stable release.

## Platform packages

- Linux release packages target x86_64 on Ubuntu 22.04. A single build supplies the AppImage, deb, rpm and tarball.
  Flatpak and Arch Linux packaging reuse the tarball. The release workflow compiles Windows x64 once and builds
  macOS for Apple Silicon and Intel, then combines those two programs into one universal app and one universal CLI.
  `packaging/macos/package.sh` makes the DMG and CLI ZIP. After touching `packaging/`, run shellcheck on the scripts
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
