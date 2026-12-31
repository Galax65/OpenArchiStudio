# Working with the BIMCraft libraries

Develop OpenArchiStudio on `dev`. It includes the BIMCraft integration and publishes the
[dev latest preview](https://github.com/OpenArchiStudio/OpenArchiStudio/releases/tag/dev-latest).
Test candidate engine revisions with the manual CI input below.

[`upstream/BIMCraft`](https://github.com/IPedrax/BIMCraft) is a Git submodule. The OpenArchiStudio commit records
the exact BIMCraft commit. Updates on BIMCraft's `main` reach our builds when we commit a new pin.
OpenArchiStudio's [package version](areas/packaging.md) is independent of the version in the submodule.
The [BIMCraft credits](bimcraft-credits.md) connect earlier integrations and ports to the people who wrote them.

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

## Before editing

Start at the repository root. Read the recorded pin even if the nested checkout is on a different commit.
Initialize a missing checkout as above. Fetching reads upstream without moving the checkout.

```sh
git ls-tree HEAD upstream/BIMCraft
git -C upstream/BIMCraft status --short --branch
git -C upstream/BIMCraft fetch --no-tags origin main
git -C upstream/BIMCraft rev-parse FETCH_HEAD
git -C upstream/BIMCraft diff --stat <pin> FETCH_HEAD
git -C upstream/BIMCraft grep -in -E '<symbol>|<task terms>' <pin> FETCH_HEAD -- crates ci .github docs
```

Replace the placeholders with the recorded SHA and the terms of the task. Search for behavior as well as names.
Trace callers and regression tests in both trees. For example, look at material priorities in both wall engines,
or compare the CI test groups with the test binaries in this workspace. Check relevant PRs and issues here and
in [BIMCraft](https://github.com/IPedrax/BIMCraft/pulls) for work in progress. A shallow checkout can compare
trees even when it lacks intervening commits. Fetch the missing history before judging ancestry or adopting changes.
If offline, use the pin and available local refs and report what could not be refreshed.

1. If the pin already provides the behavior, call it through the existing library boundary. Remove duplicate
   local logic when the same inputs, outputs and tests are covered.
2. If upstream has a useful fix, review the **whole** range from the pin to the candidate. Prefer a compatible
   `main` tip, or a smaller published revision if later changes conflict. Follow the [update steps](#updating-the-engine-or-sending-a-fix-upstream).
   Record the old and new SHA, the benefit and the checks. Leave unrelated updates out of the change.
3. If only the upstream application has it, adapt the idea to our model and test the difference. Check licensing
   and attribution before reusing source. Keep a shared engine fix upstream and local integration here.
   Never depend on an unmerged PR, a private commit or a moving branch. Coordinate contributions within the
   user's authorization.

## Crediting BIMCraft work

The submodule preserves BIMCraft's commit IDs, authors and history in its own repository. The outer
commit records who changed OpenArchiStudio. Keep the two histories separate. Never merge BIMCraft's
`main` into the application workspace.

Find the change that introduced the behavior. A release commit or the last edit to a file can point to
someone else. For example, trace the section box controls from the repository root. If the nested checkout
is shallow, the fetch below downloads its history without moving the pin.

```sh
pin=$(git rev-parse HEAD:upstream/BIMCraft)
if [ "$(git -C upstream/BIMCraft rev-parse --is-shallow-repository)" = true ]; then
    git -C upstream/BIMCraft fetch --unshallow --no-tags origin main
fi
git -C upstream/BIMCraft log -S 'pub fn box_grips(' "$pin" -- crates/core/src/view3d.rs
git -C upstream/BIMCraft show --format=fuller de135adc939f5ae072d215cbcf654f0d1fe88aaa -- crates/core/src/view3d.rs
```

Check the diff, tests, author and any co-author trailers. Use the public name or handle the contributor
uses upstream. Link each full SHA to its commit in `IPedrax/BIMCraft`. Include the PR when it explains
the origin. If squashing a local integration PR, copy the credits into the final commit body.

| Change | What to commit in OpenArchiStudio |
| --- | --- |
| Engine update | Record the full old and new SHAs, a [comparison](https://github.com/IPedrax/BIMCraft/compare/5a39982d7ca2af47a4972fec439d1b66e6d9bfe3...a8fe4fe8faab19ce33f98b0002a38004ab3d821c), the reason and the checks. Credit any newly adopted features as below. |
| Existing library API | Describe what now calls the API, identify the upstream authors and link the implementing commits. Keep the local integration under its own author. |
| Direct port | For a self-contained patch that cannot be used through the library, use `git cherry-pick -x <source-sha>`. Preserve the author, author date and co-author trailers. Keep the port as a separate commit through review and merge. |
| Adaptation | Explain what came from BIMCraft and what changed here. Credit the original authors and commits, retain applicable notices and use the local author's name for the adaptation. Reserve `Co-authored-by` for actual co-authors. |

For example, the commit body for the section box integration could include the following credit.

```text
Use BIMCraft's section box edges, grips and face movement. Keep the camera and scene in OpenArchiStudio.

Upstream-Author: Fabio Nascimento
Upstream-Commit: https://github.com/IPedrax/BIMCraft/commit/de135adc939f5ae072d215cbcf654f0d1fe88aaa
```

Repeat the author and commit lines for each source. A cherry-pick needs the source object in the outer
repository. If needed, use `git fetch --no-tags https://github.com/IPedrax/BIMCraft.git <source-sha>`
there first. The new commit has its own ID and committer. Check that the full `(cherry picked from commit …)`
line survived conflict resolution. Record the source explicitly if missing and keep local changes in a
follow-up commit. If the code needs a substantial rewrite, use the adaptation procedure instead.

For an already published change, add a row to the [credits](bimcraft-credits.md) in a new commit.
Link both sides, identify the feature and preserve any existing attribution in [NOTICE](../NOTICE).
If the evidence is incomplete, describe the gap. Never amend or rebase published commits to add credit.

## Where a change belongs

- The root workspace declares a path dependency on `bimcraft-core`, which uses `bimcraft-i18n`. The two direct
  consumers are `openarchistudio-geometry` and `openarchistudio-formats`. The default features of the upstream
  library are disabled. OpenArchiStudio selects its own point cloud readers. Cargo still builds the upstream
  library's required dependencies. Keep optional capabilities behind features when proposing changes upstream.
- The engine supplies plan points, element identifiers and GUIDs, units and dimension formatting, wall axes,
  constrained triangulation, roof slopes, coordinates, map placement, colors and the DXF reader. A DWG import
  goes through the same DXF reader as a drawing opened directly.
- The 3D view uses the engine's section box edges, grips, face movement and minimum size, and its eye-dome
  lighting for point clouds. The editor keeps its own scene and camera.
- The engine calculates tile coverage and coordinates. It supplies Overpass queries, the offline world map,
  place search and survey system suggestions. The UI catalog reads the suggestion labels from the engine.
  OpenArchiStudio handles network access and projects the results into the active site.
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
   [record the range and credits](#crediting-bimcraft-work) in the outer commit. Reverting that commit
   and updating the submodule restores the previous pair.

## Contributing upstream

For a shared engine fix, prefer an upstream PR first. Obtain authorization before publishing to another
repository. Start a topic branch in a separate BIMCraft clone or inside the submodule. Reproduce the issue with a small
synthetic example, test it with BIMCraft's own tools and propose the commit from your fork to BIMCraft's `main`.
Keep changes to OpenArchiStudio's editor, layers, project format and import adapters in the outer repository.
After the fix lands, update the pin to the accepted upstream commit. If you worked inside the submodule, save your
branch before restoring the pin. A private fork commit would leave other developers and CI unable to check it out.
