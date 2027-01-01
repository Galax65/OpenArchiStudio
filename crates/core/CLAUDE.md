# openarchistudio-core

The commands and the engine that runs them, over six crates that hold the rest: [geometry](../geometry/CLAUDE.md), [formats](../formats/CLAUDE.md),
[parametric](../parametric/CLAUDE.md), [model](../model/CLAUDE.md), [drawing](../drawing/CLAUDE.md) and [exchange](../exchange/CLAUDE.md), one over another. This one
gives all of it out under its own name, so a front end depends on `openarchistudio-core` alone, a thin shell over [`Session`](src/engine.rs); "the core"
below is the seven of them. None has a UI toolkit (a rule in the root `CLAUDE.md`). Each crate's notes list its modules; the write-ups by
area are in `docs/areas/`, which this file points at by task.

## The seven crates

- **An edit builds its crate and those over it.** So new code goes in the lowest crate that has what it needs, and its test beside it or in
  [crates/core-tests](../core-tests/CLAUDE.md).
- **A module may have a part in several crates** under one name: `view3d` has its camera in parametric, its solids in the model, its picture in
  drawing. The higher part begins with `pub use openarchistudio_<below>::view3d::*;`, so `crate::view3d::X` is the same wherever it is written. Look for an item with
  a search over `crates/*/src/view3d*`. An item that a lower crate comes to need moves down with what it uses.
- **What a higher crate uses is `pub`.** The crates are no interface to the outside: only this one is.
- **An `impl` stands in the crate of its type.** Where that would pull a type up, write a function of the higher module instead
  (`graphics::dress`, `view3d::background::paint`).
- **A new crate** is named in `ci/fast-build.toml`, in both profiles (`Cargo.toml`, `ci/local-tests.toml`), in `crates/build-id/build.rs`, and in the i18n
  tools' `CORE` list ([why the crates are as they are](../../docs/build-architecture.md)).

## This crate's modules

`commands.rs`: the list of every command (`ALL`): what the CLI, scripts and MCP run. `commands/`: what they do, a file for each area, whose
first line says which: `files`, `params` (what they read their parameters with), `pictures`, `looks` (a view's graphics), `drawings`
(sections, sheets), `building` (levels, walls, openings, floors, rooms), `roofs`, `stairways`, `masses`, `structure`, `runs`, `electrical`, `sizing` (the
building codes' sizing), `standards`, `grounds` (the site), `project_place`, `osm`, `imports`, `notes` and `note_types` (annotation), `materials`, `definitions`
(parameters and objects), `types`, `styles`, `settings`, `modify`, `moving`, `arranging` (Align and Distribute), `shaping`, `naming`, `removal`, `queries`. `engine.rs`: `Session`, which runs them (rollback, undo).
`bridge.rs`: the control port's protocol, which the window and `mcp --connect` share. `central.rs`, `central/`: a project worked on in a shared folder
([worksharing](../../docs/worksharing-agents.md)). `cowork.rs`: what Co-Work needs of the engine: the deltas that keep a guest's copy the host's model,
a guest's command on the host, each person undoing their own edits ([Co-Work](../../docs/areas/cowork.md)). `publish.rs`: publishing sets and `publish`.
`browser/run.rs`: [the browser's organization](../../docs/areas/desktop.md#the-project-browsers-organization). `groups/`: groups kept to their types after each
command. `constraints.rs`: locked dimensions kept after an edit. `rehost.rs`: [opening rehosting](../../docs/areas/objects.md). `framing/edit.rs`, `timber.rs`: members
edited one by one, `timber_framing`. `clash.rs`: Coordination. `clipboard.rs`: Copy, Cut and Paste ([copy and paste](../../docs/areas/copy-paste.md)).
`relevel.rs`: Change Base Level. `inquiry.rs`: Select by ID. `parameters.rs`: parameter commands and tables. `assets_file.rs`: `.oasassets` files. `autosave.rs`:
background snapshots. `files.rs`: file extensions. `geo.rs`: OpenStreetMap areas ([geofetch](../../docs/areas/geofetch.md)). `sample.rs`, `sample/`: the sample house and
the benchmark towers. `testing.rs`: what both crates' tests share.

## Where a change goes

- **A feature is a command** (a new one, or a parameter of one) with a stable id, a params doc
  written for agents, a JSON `run`: its entry in `ALL` (`commands.rs`), its function in the area's file of `commands/`. Its test drives it through `Session::execute`, as the CLI, scripts
  and MCP do. A command that makes an element returns what it made; one that changes the project goes through `Session::model_mut`.
- **A rule on the model** is a check in `Model::check` (the model crate's `model.rs`), with an error that says what to fix. The engine rolls back
  when it fails, so a command never needs its own undo. Several commands that are one action go in `Session::transaction`: all or
  nothing, and one undo step (`script_atomic` is a script in one; `script_dry_run` runs one and takes it back, and says what it
  would have made, changed and removed).
- **A new kind of element** is a variant of `Element` and its arms in the places that match on it (`category`, `params`,
  `level_of`, `element_json`, copy and delete, IFC, import, the schedules' `OWN` table): the compiler lists them.
- **A section's or an elevation's type** is in the model's `headings.rs` (marks, heading, numbering and lettering); drawing's `render.rs` draws it,
  `commands/note_types.rs` edits it through `section_type`/`elevation_type`, and `model.rs` stores its map and checks it.
- **Scripts can reference results**: `@name = command {params}` names a line; later whole-string values `@name`, `$last`,
  `$-2` use an earlier result's `id`, or a path such as `@walls.ids.0` reads a field. `engine::script_line` reads the same
  syntax for execution and control-port preflight. Expand parameters before calling `execute`, keeping validation,
  plugin permissions and read-only checks there. `tests/integration/script_references.rs` covers public session and bridge flows.
  Expansion charges 128 bytes per value plus UTF-8 string/key bytes against 16 MiB per line before cloning, and limits
  depth to 128, including external replies. Keep reference diagnostics bounded; never print an entire earlier reply.
- **References hold GUIDs**, never ids (`ids.rs`, the root rules); library entries are named in memory and held by GUID in a file. The detail is in *Ids and GUIDs* below.
- **Native project versions.** Both project readers require the current `FORMAT`. `lenient.rs` reports unknown
  fields within this format. Register each new element category in `lenient::element`. Preserve the original
  on partial reads and keep the same checks in the CLI and the desktop.
- **A session may only read** (`Session::read_only`: the agents a window lets only read, `mcp --read-only`). `execute` refuses there what
  replaces the project (`REPLACES`), undo and redo, and a command given the project's own file as `path` or `save`; whatever else
  changed the project, its history or the phase and option it makes things in is taken back and refused. So a new command needs
  nothing for it, but one that writes a file takes its path as `path` or `save` (`read_only_tests.rs` sweeps every command).

## Ids and GUIDs

The id, six digits from `FIRST_ID` (100000) up, is what people, agents and schedules use, and
may be given anew when an element comes in from another file (`insert`, `Elements::insert_as`); the GUID is made once and never
changes. A copy is a new element: a new id and a new GUID. IFC writes the GUID as the GlobalId and reads it back.

- **Elements.** Anything that points at an element holds its `Guid`, never its `Id`: a new element kind lists its references in
  `visit_refs!` (`Element::refs_mut`), and new code finds elements by either (`Key`, `Model::same`, `Model::guid`). A command
  takes an element by id or GUID: `Guid` reads a number as the id it names, `Model::resolve` swaps it for the GUID after the
  command, and `Model::check` refuses one left over.
- **The library** (`library.rs`): each type, material, picture, object, parameter, view filter and template, phase, phase
  filter, option set and option is an `Entry` of `Model::library`, its id counting down from `LAST_ID` (999999) in the same id
  space. Code names entries as it always has; a file holds their GUIDs (`Model::to_json`, `names_from_file`). A new name
  reference goes in `Element::lib_refs_mut` or `Model::lib_refs_mut`; a new kind of entry in `Kind` and `library_names` (and
  `copy_definition` for Insert from File); a new rename calls `Library::renamed`. `Model::sync_library` (after every command)
  gives new entries theirs. An object's types and parameters are entries (`object: name`), so a component's type and instance
  values are GUIDs in a file; inside an object, its parts name its parameters as its formulas do.
- **Parts** hold their own `id` and `guid` (`Layer`, `Form`, `Symbol`; the `HasPart` trait, listed in `Library::parts` by
  `parts_now`). An edit that gives a list again keeps them by place (`keep_parts`); the sync gives new ones (and a copy, which
  holds another's, its own; the one that held it before keeps it). A new kind of part implements `HasPart` and goes in
  `parts_now`, `sync_parts` and `forget_parts`.

## Read by task

| Task | Read |
|---|---|
| Levels, walls, floors, roofs, ceilings, shafts, stairs | [levels, walls and roofs](../../docs/areas/levels-walls-roofs.md) |
| Building codes, their rules and checks (fast and spatial) | [building codes](../../docs/areas/building-codes.md) |
| Plans, sections, 3D, visibility and graphics, templates, scale and detail | [views and graphics](../../docs/areas/views-and-graphics.md), [performance](../../docs/performance.md) |
| Schedules and project parameters | [schedules](../../docs/areas/schedules.md), [parameters](../../docs/areas/parameters.md) |
| Phases and design options | [phasing](../../docs/areas/phasing.md) |
| Masses and what they make | [masses](../../docs/areas/massing.md) |
| Objects, forms, materials, textures, paint, favorites | [objects](../../docs/areas/objects.md) |
| Beams, columns, footings, pipes, conduits, fixtures | [structure and MEP](../../docs/areas/structure-and-mep.md), [disciplines](../../docs/disciplines.md) |
| Concrete, formwork and steel of a member, bar marks, the steel list, the cut plan, material takeoffs | [quantities](../../docs/areas/quantities.md) |
| A reinforced member's detail drawing (beam, column, footing, floor): sets of bars, tags, sections | [rebar detail](../../docs/areas/rebar-detail.md) |
| IFC export or import | [looking at the result](../../docs/areas/looking-at-results.md): the IfcOpenShell checks; [grid exchange](../../docs/areas/ifc-exchange.md) |
| Coordinates: base and survey points, locations, shared coordinates | [coordinates](../../docs/areas/coordinates.md) |
| OpenStreetMap buildings, their shells, fetching buildings | [OSM import](../../docs/areas/osm-import.md), [geofetch](../../docs/areas/geofetch.md), [masses](../../docs/areas/massing.md#building-shell) |
| Autosave and recovery | [autosave](../../docs/autosave.md) |

## Testing

- Filter while you work: `cargo verify core <part of a name>`. A module's own tests carry its path, so `schedule::`,
  `view3d::`, `phasing::`, `graphics::`, `render::`, `library::`, `walls::` and `snap::` each run one area.
- **The tests that drive the engine through commands, as a front end does, are a crate of their own**,
  [crates/core-tests](../core-tests/CLAUDE.md): an edit of one never builds the core. New tests go there. Only what a module can't
  show from outside is tested inside it.
- **What the core holds its shortcuts to in tests** (a check of the whole model beside the check of what changed, a twin that goes
  through every element, a counter of what was looked at) is `#[cfg(any(test, feature = "oracles"))]`: both crates' tests see it, and no
  application is built with it. `testing.rs` is what the tests of both share: a house, a board, random edits.
- A test through the public interface is a module of `tests/integration/main.rs`: one program, since each holds the whole core. A test
  that reads library parts goes to the command line's, `apps/openarchistudio-cli/tests/integration/`, so that a change of the
  reader doesn't build the core's tests again: the core depends on `openarchistudio-objects` nowhere, not even for tests.
- `Model::check` runs after every command, several times over in tests, so what it repeats is dear. Object definitions are built once
  and remembered while they stay as they passed (`object/passed.rs`).
- `hostile_params_never_panic_or_break_the_model` (`engine/tests.rs`) runs the sweep in [tests/sweep.rs](../core-tests/tests/engine/tests/sweep.rs).
  It tries the [shared inputs](../test-support/src/inputs.rs) against each command within the runner's thread budget.
  Its cost grows with the commands and the payloads. A command that left the very model it was given is not checked or
  drawn again. `cargo verify all` runs it, and `cargo verify core hostile_params`; the quick tier leaves it out. CI runs it on Linux
  only, with the two random-edit oracles of the 3D scene (`view3d_update_tests::random_edits_*`): they check the model's logic,
  and were two thirds of the core's test time on Windows. A new command gets payloads with its real keys and a target in the
  sweep's base project (the detailing commands' are `detail_tests::sweep_payloads`, which also makes the base's detail lines,
  regions, group and Linework).
- Drawings and IFC are tested through their output (pixels of the PNG, entity references in the STEP file), not through the
  structures that make them.

## Working in the big files

`model.rs`, `render.rs`, `import.rs`, `commands.rs` (the list) and `core-tests`' `tests.rs` are thousands of lines: find what you need with a search
(`edit("name"`, `fn name`), read the part, and anchor a scripted edit on text that is unique in the file: a doc comment is often
repeated. The compiler makes a file's code on one processor, all of it again after an edit, so a new area gets a file of its own. Its tests go in their own file or module, not on the end of `tests.rs`.

## The spatial core

The core caches what it works out from the model and keeps the whole computation as the oracle of each cache
([the plan](../../docs/spatial-core-plan.md), [performance](../../docs/performance.md)). Its modules:

- `derived.rs`: what elements point at, both ways, the walls by plan tile and height, components and runs by height band, the
  kinds a project has few of, components by level and plan tile, and each level's room plan, each schedule's table, each
  dimension's snap anchors and each level's tags of no view kept for the elements' state (a command's copy makes them
  again). The lookup is brought up to date by what changed (`Model::lookup`).
- `schedule/rows.rs`: schedules' rows, each edit making again those it reaches ([schedules](../../docs/areas/schedules.md)).
- `walls/index.rs`: the walls and runs by plan tile and height, kept with the model (`Model::wall_index`) and brought up to
  date from the one before by what a command changed (`Index::updated`); in tests held to the index made of every element.
- `rooms.rs`: rooms' boundaries, each level's found once for the model, its plan kept with `derived`. `shared.rs`: copy-on-write
  geometry definitions and allocation identities.
- `ids/revisions.rs`: runtime revision columns. `bounds.rs`: byte-budgeted conservative primitive bounds. `object/bounds.rs`:
  conservative form envelopes without triangulation.
- `view3d/update.rs`: a scene brought up to date by what an edit changed. `view3d/fragments.rs`: bounded primitive fragment reuse. `view3d/screen.rs`: what is near a pixel, for snapping in 3D (the Measure tool, a 3D dimension): a hierarchy over the scene's triangles, walked nearest first ([performance](../../docs/performance.md#the-measure-tool-on-a-big-3d-view-and-a-sections-pan-and-zoom-on-the-card-2026-12-06)).
- `oracle_tests.rs`: random edits checked against the full computation: of walls and what is in them (`edit`), of 2D (`edit_2d`) and
  of the other kinds (`edit_more`: 3D dimensions and cameras, shapes, roofs, schedules, bars, symbols).
  `crosscheck.rs` compares independent quantity tables with native schedules ([schedules](../../docs/areas/schedules.md)).

A new element kind or field reaches it in three places: its rules in `Model::check_element` (or the project rules round it), its
references in `visit_refs!` (the lookup follows them both ways), and anything a cache reads that the element's own change doesn't
say (a type, a level, a neighbour) as a dependency of that cache. A new part of an element (`HasPart`) goes in `library.rs`'s
`element_parts` too, so a command's library is synced by what it changed. An imported shape (`imported.rs`) is drawn only while
its key holds, which reads the element's type, what it points at and the doors and windows in it: a cache of 3D geometry
rebuilds an element when any of those changes, as it does for its layers and voids.
A new kind is also edited at random by one of the oracles, or named in `oracle_tests.rs`'s `NOT_EDITED_AT_RANDOM`:
`every_kind_of_element_is_edited_at_random_or_named_as_not` fails until one or the other is done.

**Nothing in a command's path looks at every element.** An edit of one element of a million costs milliseconds only while
the work after it follows what changed; one loop over `m.elements` in a command, a check or a helper they call makes every
edit as slow as the project is big (a footing's glue, the circuits' check and a move's run index each did, and each cost
an edit of 360,000 elements 20 to 90 ms). Ask the lookup instead (`Model::lookup`): what points at an element
(`referrers`), the walls near a point (`walls_near_at`), the kinds a project has few of (`rare`, and add a kind to
`derived::RARE` when it is one), components by level and tile (`components_near`), runs near a point
(`walls::RunsNear`); keep the loop over every element as the test's twin. `examples/performance.rs` times the edits on the
tower: compare two sizes, as below.

## Shared geometry definitions

`Model::types`, `materials` and `objects` use `shared::Shared`: ordinary reads and mutable map/type access work through
`Deref`/`DerefMut`; assigning a newly constructed plain value uses `.into()`. Cloning a model shares these definitions.
A retained allocation identity detaches on mutable access, so a derived geometry key can detect library-only edits,
including edits made directly to a mutable model. `Shared` serializes transparently; it introduces no file-format field.
`Shared::identity()` supplies a weak token that retains no definition data; it also detaches when a unique strong
owner is mutated. `SectionWork` checks elements, these weak identities and language before reuse, without holding
an `Arc<Model>` or whole old library maps. Cached level/model extents also check CAD bulk and point-cloud bounds
using names and numeric metadata, retaining none of their entities/points. Authoritative model snapshots still
share definition ownership.

The cache regression target is `crates/core/tests/integration/spatial_cache.rs`. It covers direct type/object edits, shared snapshot
isolation, undo/redo branches and serialization compatibility. Persistent geometry fragments and their byte-budgeted
eviction remain separate work; a correct reusable-work key alone does not complete spatial-plan piece 6.

## Runtime revisions and conservative bounds

`Elements::revision_snapshot` retains only copy-on-write stamp columns, with no old elements or model ownership.
Compare snapshots across skipped edits, undo and branches with `changed_since`; mutable access conservatively
revises an element, while mutable iterators revise only yielded items. These stamps never enter serialized files
or semantic equality. `tests/integration/revision_metadata.rs` covers the contract. Deletion's indexed production path is
compared with its retained full-scan implementation in unit tests; avoid mutable sweeps for read-only filtering.

`bounds::BoundsCache` offers lazy column/footing, straight-run and supported component bounds under a configurable
byte budget (16 MiB by default), including conservative tree-root/node charges. It checks the requested element,
its levels and used type dimensions without holding a model snapshot or old library data. Components also check
a weak object-map identity and their own adaptive frames; narrowing this to individual object definitions is pending.
An adaptive object has no envelope (`ObjectDefinition::conservative_bounds` is unknown): a component of one is boxed by what
its points make it build. `ObjectDefinition::conservative_bounds`
handles swept profiles and imported meshes without triangulation. Voids and revolved forms currently return unknown.
`Unknown` means a query must retain the object; only `Empty` means the id is absent. These conservative boxes must
not replace exact framing extrema. Hosted geometry, spatial discovery and renderer integration remain further work.
Tests compare bounds with fresh solid/object vertices, including mirrored and rotated instance placement.

`render::SectionCache` is an optional, bounded first fragment cache (128 MiB by default, which the tower's 1.56 GB of
fragments overflows until it thrashes; nothing uses it yet, for the reasons in `docs/spatial-core-review.md`). It retains isolated
column/footing and run geometry with exact framing extrema, and shares geometry with completed `SectionWork`.
Run appearance is applied from the current snapshot, including material ordinals used for texture ids. Eviction
releases cache ownership while an active work object remains valid. `stats()` distinguishes primitive hits/builds,
uncached preparation, and all elements visited; assembly still scans the model, and unsupported categories still
use the full path. Desktop adoption and the complete spatial dependency contract are pending. The output target
is `tests/integration/primitive_fragments.rs`, with fresh pixels, picking, faces, coverage and overlays as the oracle.

`SectionWork::new_deferred[_cancellable]` is a separate opt-in core path: supported components begin with form
envelopes, and fitting/datum queries resolve only extrema that can affect an exact endpoint. Unsupported objects
keep full preparation. `new` remains the full oracle. `preparation_stats()` counts deferred/resolved extrema,
independently of visible mesh generation. `tests/integration/component_preparation.rs` compares exact framing, datum ends,
pixels, picking, face names and coverage, including tower views. Lazy fitting, datum and extent queries are cancellable
(`section_fit_cancellable`, `SectionOverlay::new_cancellable`): cancelled, a component's extrema are whole or unresolved
and the model's extent stays unset, so the same work goes on to the exact answer; the tests sweep the checkpoints. The
section worker uses this path. Round runs are deferred the same way (`deferred_runs`): a box now, the tube only when the
picture shows it or the line's plane crosses its box, which takes most of what the work holds (`docs/spatial-core-review.md`). The cells lie beside `placed` by place, since framing asks of every element and a
hash per element cost more than deferring saved.

A model that has not built its lookup answers `Model::levels` and similar by scanning every element, which would make
preparation quadratic (116 s against 2 s at 100 storeys), so every way of making a `SectionWork` builds it first. Other full
passes, such as `view3d::solids` for the 3D scene, don't yet: measure those through a `Session`.

When measuring preparation or a drawing, compare the cost per element at two sizes of the tower, not totals: the shafts per slab
and walls per tile were found that way, and neither showed in a total at 10 storeys.
