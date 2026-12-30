# Working on the BIMCraft branch

The `bimcraft` branch builds the OpenArchiStudio desktop and CLI against the Rust engine in
[`upstream/BIMCraft`](https://github.com/IPedrax/BIMCraft). That directory is the upstream Git repository.
OpenArchiStudio records its commit, so pulling a change here never silently advances the engine to today's main.

## Checkout

```sh
git clone --branch bimcraft --recurse-submodules https://github.com/OpenArchiStudio/OpenArchiStudio.git
cd OpenArchiStudio
git submodule status
cargo verify build
```

In an existing checkout, run `git submodule update --init --checkout` after switching to this branch or pulling a
new pin. Commit or save any work inside the submodule first. An archive of the outer repository alone omits the
engine. After checkout and `cargo fetch --locked`, builds can use cached sources offline. The installed editor
and CLI have no dependency on a second installation, a Git checkout or network access.

## Where a change belongs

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
  in the nested repository and are not distributed by this branch.

## Updating the engine or sending a fix upstream

To try an upstream commit on GitHub, run **CI** on the `bimcraft` branch with its full, reviewed
BIMCraft commit SHA. The Linux, Windows and IFC jobs use that revision for this run alone.
Leaving the field empty tests the pin. Neither option changes the branch or publishes a preview.

```sh
gh workflow run ci.yml --ref bimcraft -f bimcraft_revision="$(git -C upstream/BIMCraft rev-parse HEAD)"
```

1. Start a general fix on a topic branch **inside** `upstream/BIMCraft`, based on the pinned commit. Use a
   synthetic reproduction and the upstream tests. A commit there can be proposed to BIMCraft independently
   of the OpenArchiStudio application. Keep project-specific changes in the outer repository.
2. To evaluate an upstream revision locally, fetch `main` inside the submodule and check out the chosen commit there.
   Review the incoming source, manifest, build scripts and license changes. Record only a commit that a clean
   checkout can fetch from the configured upstream URL. Keep the two Cargo lockfiles in sync with its requirements.
3. Use `cargo verify geometry formats` for the shared primitives, then `cargo verify` for application behavior.
   Reopen a project, compare its plan, 3D view and sheet, and check undo, object identity and exports before
   adopting a new engine. The [examples](../samples/README.md) are suitable public inputs.
4. Inspect `git diff --submodule=log`, stage the gitlink and any required integration changes together and
   commit in the outer repository. Reverting that commit and updating the submodule restores the previous pair.
   The [rolling preview](areas/packaging.md) has its own release tag.
