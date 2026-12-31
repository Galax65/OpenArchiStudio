# Working with the BIMCraft libraries

Develop OpenArchiStudio on `dev`. It includes the BIMCraft integration and publishes the
[dev latest preview](https://github.com/OpenArchiStudio/OpenArchiStudio/releases/tag/dev-latest).
Test candidate engine revisions with the manual CI input below.

[`upstream/BIMCraft`](https://github.com/IPedrax/BIMCraft) is a Git submodule. The OpenArchiStudio commit records
the exact BIMCraft commit. Updates on BIMCraft's `main` reach our builds when we commit a new pin.
OpenArchiStudio's [package version](areas/packaging.md) is independent of the version in the submodule.

## Checkout

```sh
git clone --branch dev --recurse-submodules https://github.com/OpenArchiStudio/OpenArchiStudio.git
cd OpenArchiStudio
git submodule status
cargo verify build
```

In an existing checkout, run `git submodule update --init --checkout` after switching branches or pulling a
new pin. Commit or save any work inside the submodule first. An archive of the outer repository alone omits the
engine. After checkout and `cargo fetch --locked`, builds can use cached sources offline. The installed editor
and CLI have no dependency on a second installation, a Git checkout or network access.

## Where a change belongs

- The root workspace declares a path dependency on `bimcraft-core`, which uses `bimcraft-i18n`. The two direct
  consumers are `openarchistudio-geometry` and `openarchistudio-formats`. The default features of the upstream
  library are disabled. OpenArchiStudio selects its own point cloud readers. Cargo still builds the upstream
  library's required dependencies. Keep optional capabilities behind features when proposing changes upstream.
- The engine supplies plan points, element identifiers and GUIDs, units and dimension formatting, wall axes,
  constrained triangulation, roof slopes, coordinates, map placement, colors and the DXF reader. The editor uses
  these Rust types directly. A DWG import goes through the same DXF reader as a drawing opened directly.
- The packages under `crates/` extend those types where a project needs different behavior. For example,
  `geometry/src/walls.rs` adds a signed position beyond the end of a wall. Joins can use it without changing
  how the engine projects a point onto the finite segment. The project keeps its own far-origin area calculation.
- `model/src/project_layers.rs` holds the layer catalogue and view combinations. Wall contacts consult the
  combination before comparing building-material priorities. The drawing and editor caches respect these groups.
  `archicad::attach` registers the project and library readers on the application session.
- OpenArchiStudio owns the application session, object evaluation, ARCH/OAS storage, undo history, UI and
  command registry shared with the CLI and MCP. Updating the engine does not register upstream commands,
  readers or executable object scripts in that session. The upstream desktop and CLI are separate build targets
  in the nested repository. The distributed binaries come from `apps/openarchistudio` and `apps/openarchistudio-cli`.
  The [Archicad reader](../crates/archicad/README.md) handles PLN and PLA in OpenArchiStudio.

## Updating the engine or sending a fix upstream

To try an upstream commit on GitHub, run **CI** on the `dev` branch with its full, reviewed
BIMCraft commit SHA. The Linux, Windows and IFC jobs use that revision for this run alone.
Leaving the field empty tests the pin. Neither option changes the branch or publishes a preview.

```sh
git -C upstream/BIMCraft fetch --no-tags origin main
git -C upstream/BIMCraft show --stat FETCH_HEAD
gh workflow run ci.yml --ref dev -f bimcraft_revision="$(git -C upstream/BIMCraft rev-parse FETCH_HEAD)"
```

1. Review the incoming source, manifests, build scripts and licenses. Check out the selected SHA with
   `git -C upstream/BIMCraft checkout --detach <sha>`. Use a commit available from the URL in `.gitmodules`.
2. Resolve integration changes in OpenArchiStudio. Check both `Cargo.lock` and `crates/ui-rune/Cargo.lock`.
   The manual CI override uses the existing lockfile. A version or API change may need a branch with updated
   lockfiles or adapter code before the locked build can pass.
3. Use `cargo verify geometry formats` for the shared primitives, then `cargo verify` for application behavior.
   Reopen a project, compare its plan, 3D view and sheet, and check undo, object identity and exports before
   adopting a new engine. The [examples](../samples/README.md) are suitable public inputs.
4. Inspect `git diff --submodule=log`, stage the gitlink and any required integration changes together and
   commit in the outer repository. Reverting that commit and updating the submodule restores the previous pair.

## Contributing upstream

Start a topic branch in a separate BIMCraft clone or inside the submodule. Reproduce the issue with a small
synthetic example, test it with BIMCraft's own tools and propose the commit from your fork to BIMCraft's `main`.
Keep changes to OpenArchiStudio's editor, layers, project format and import adapters in the outer repository.
After the fix lands, update the pin to the accepted upstream commit. If you worked inside the submodule, save your
branch before restoring the pin. A private fork commit would leave other developers and CI unable to check it out.
