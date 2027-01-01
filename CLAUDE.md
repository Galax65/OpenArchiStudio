# OpenArchiStudio: instructions for agents

OpenArchiStudio is a desktop BIM editor written in Rust. Follow the [Rust and library rules](AGENTS.md). See [object formats](crates/oas/CLAUDE.md) and [library import](crates/object-library/CLAUDE.md).
The desktop, CLI and MCP share one engine. See [status](docs/status.md) and [roadmap](ROADMAP.md).

Use the [source checkout instructions](README.md#build-from-source) for `dev`. Before edits and PR reviews,
run the [BIMCraft reuse check](docs/bimcraft.md#before-editing) in the integration guide. Read the
[packaging guide](docs/areas/packaging.md) for development previews, stable tags and manual CI checks.

## Rules

- **Never crash.** No `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!` or `unreachable!` outside tests (the workspace
  lints deny them), and no `unsafe`. Parameters, files and MCP input are hostile: check that numbers are finite and in range,
  and cap sizes (`MAX_POINTS`, `MAX_TEXT`, `MAX_COORD`); a whole file read is held to the memory the machine has free
  (`memory.rs`), since running out of it is a crash nothing catches. `Session::execute` runs every command under
  `catch_unwind` and restores the model on any failure; `hostile_params_never_panic_or_break_the_model` sweeps every command.
- **Everything is a command** (`ALL` in `crates/core/src/commands.rs`, its code in `commands/`): a stable id,
  a params doc written for agents, and a JSON `run`. The CLI, scripts and MCP all go through `Session::execute`, so new
  behaviour is a new command or parameter, with a test.
- **Every element has an id and a GUID** (`ids.rs`). The id (six digits from 100000) is for
  people and may change when an element comes in from another file; the GUID never changes, and anything that points at an
  element holds it. Library entries (`library.rs`: types, materials, objects, phases, …; ids down from 999999) and parts
  (`HasPart`) have both too. Everything new follows this standard: what to register where is in
  [crates/core/CLAUDE.md](crates/core/CLAUDE.md#ids-and-guids).
- **Use the current native format.** `Model::read` requires `FORMAT` and lists unreadable fields of a current
  file in `left_out`. Save an incomplete document to a separate file to protect the original.
  Commands keep `deny_unknown_fields`. Remove superseded prerelease readers and update fixtures with each format change.
- **Validate in one place.** Commands build elements; `Model::check` validates the whole model after each command and the
  engine rolls back when it fails. New rules go there, with an error that says what to fix.
- **Documentation is English.** Docs under `docs/`, `README.md` and elsewhere are English; Russian only where asked.
- **No code values in code.** A standard's, utility's or practice's number is a building code's rule in `data/codes/`,
  with its source; Rust holds the method, physics and caps ([building codes](docs/areas/building-codes.md)).
- **Original content.** Keep project and library migration focused on Archicad. Keep vendor content out of the built-in library and distribution.
  Use original or openly licensed assets. The lettering of drawings is drawn in code (`font.rs`), the exceptions being
  IBM Plex under the OFL, the interface's font and one text types letter notes in (`assets/fonts`, read by `text.rs`;
  `NOTICE` and each OFL.txt go in every package), and PDFium's Foxit fonts (BSD-3, `NOTICE`) for a placed PDF's text (hayro); a text type may also name a font the user's system has, read where it is and never bundled or copied into a project.
- **The core has no UI.** `openarchistudio-core` must not depend on a UI toolkit, so front ends stay swappable.
- **The UI is thin.** `crates/ui-egui` reads `session.model` and changes it only through `Session::execute`, never by editing
  the model. Logic any front end needs (what a plan shows, what's under the cursor) belongs in the core: the canvas draws
  `render::draw` and picks with `Drawing::pick`. UI behaviour is tested with egui_kittest: clicks at model points
  (`BimApp::screen`), buttons by label, keys (`crates/ui-egui/src/tests.rs`).
- **Only the desktop app reaches the network, and only for these.** [`crates/update`](crates/update/CLAUDE.md): GitHub's
  releases, checked at start unless the user turned it off; and, through [the plugin sandbox](crates/plugin/CLAUDE.md), the
  HTTPS feed and archive of a plugin the user allowed to update, at start and when asked. [`crates/assistant`](crates/assistant/CLAUDE.md):
  the AI provider the user chose, once they have given a key and sent a message; what it reads of the open project goes with
  it. [`crates/cowork`](crates/cowork/CLAUDE.md): the host or guests the user chose, by a code or an address, never a server;
  discovery stays on the LAN. [`crates/geofetch`](crates/geofetch/CLAUDE.md): OpenStreetMap's buildings and map tiles when
  asked for, never by a plugin or a Co-Work guest. The optional `live` reader only queries local Archicad on loopback. Disable proxies and redirects. The core, the CLI
  and the MCP server depend on none of the four (they link the updater through the sandbox, with no network), and a test reads
  every manifest. What comes from the network is hostile, and no test reaches it.
- **Test first.** Write the failing test, watch it fail, then write the code. Drawings and IFC are tested through their output:
  pixels of the PNG, entity references in the STEP file.
- **Keep the agent docs layered.** This file stays short: the rules, the checks, the conventions and a map of the modules. A
  feature's detail lives in `docs/areas/<area>.md` or the nearest crate's `CLAUDE.md`, never here (see the end of this file).

Keep public examples reproducible from original inputs. Follow [the test data rules](AGENTS.md#public-examples-and-private-tests) for instructions, captures, commits and reports.

## Before you finish

`cargo verify all` ([crates/verify](crates/verify/CLAUDE.md)): formatting, Clippy with warnings denied and every test, as fast as
the machine's memory allows. While you work, `cargo verify` checks what the change can break.


## Looking at the result

After a change, look at what it makes, as the area says. How to do it for each kind of result is in
[docs/areas/looking-at-results.md](docs/areas/looking-at-results.md): the desktop in its three looks (a screenshot of the window,
rendered without a display), plans and ceiling plans, the 3D view, scale, detail level and style, schedules, sheets as PDF,
IFC with IfcOpenShell, structure and the discipline tabs, IFC import. For the packages see [docs/areas/packaging.md](docs/areas/packaging.md).

## Conventions

Millimetres; x east, y north, z up. A project's units (`Model::units`, `units.rs`) change only what's shown and typed:
drawings, schedules and the desktop format lengths with `Units::length` and areas with `Units::area`, and read typed
lengths with `Units::parse`; files, JSON and every command stay in millimetres. A project's language (`Model::language`,
`language.rs`) is what its drawings print and what new names come in: the core passes the English word through
`Language::word`. The desktop's words go through `lang::t`, `lang::tf` and `lang::tc`. Translations live in
`translations/project/*.po` and `translations/ui/*.po`, compiled into the app with English fallback. Mark indirectly
selected English messages with `openarchistudio_i18n::msg!` (`ui_msg!` for core-owned interface labels), and run `cargo i18n update`;
see [translations](docs/areas/translations.md). The core's messages stay English, because agents read them.
The selection is the model's, not a view's: opening any view (a plan, a section, the 3D view, a sheet, a schedule) keeps it
(`BimApp::open_sheet`), each view shows it, and a schedule's rows (`schedule::Table::ids`, `elements` in the command's output)
highlight what's selected and pick what they list.
Every view has the right-click menu of `context.rs`: an item is an `Action`, offered by `context_items` and done by
`act`.

## Module map

One line per crate. A crate's modules, one line each, are in its notes; a feature's write-up is in `docs/areas/`.

The core is seven crates, one over another. Each re-exports the one below, so `openarchistudio_core` has all of it, and code outside names only that:

| Crate | Holds |
|---|---|
| [geometry](crates/geometry/CLAUDE.md) | ids, units, languages, geometry in plan and space |
| [formats](crates/formats/CLAUDE.md) | files and pictures that need no model: point clouds, DXF, maps, PDF, fonts, spreadsheets |
| [parametric](crates/parametric/CLAUDE.md) | objects: formulas, sketches, constraints, solids |
| [model](crates/model/CLAUDE.md) | elements, `Model::check`, the library, schedules, codes, sizing |
| [drawing](crates/drawing/CLAUDE.md) | plans, sections, sheets, the 3D scene |
| [exchange](crates/exchange/CLAUDE.md) | IFC, BCF, links, exports |
| [core](crates/core/CLAUDE.md) | every command, `Session`, central projects, Co-Work's deltas |

Put new code in the lowest crate that has what it needs: an edit builds its crate and those over it, nothing below. A module may have a part
in several of them under one name (`object`, `view3d`): `crate::object` has them all from there down. [Why and how](docs/build-architecture.md).

Tests: [crates/core-tests](crates/core-tests/CLAUDE.md), the engine driven through commands, and [test support](crates/test-support/CLAUDE.md).
`crates/build-id`: a build's identity ([notes](crates/build-id/CLAUDE.md)).

Areas: [levels, walls and roofs](docs/areas/levels-walls-roofs.md), [structure and MEP](docs/areas/structure-and-mep.md), [adaptive objects](docs/areas/adaptive-objects.md), [annotation objects](docs/areas/annotation-objects.md), [assets](docs/areas/assets.md), [classification](docs/areas/classification.md), [coordinates](docs/areas/coordinates.md), [copy paste](docs/areas/copy-paste.md), [curtain walls](docs/areas/curtain-walls.md), [export](docs/areas/export.md), [groups](docs/areas/groups.md), [ifc exchange](docs/areas/ifc-exchange.md), [ifc import](docs/areas/ifc-import.md), [massing](docs/areas/massing.md), [materials](docs/areas/materials.md), [morphs](docs/areas/morphs.md), [objects](docs/areas/objects.md), [opening surrounds](docs/areas/opening-surrounds.md), [osm import](docs/areas/osm-import.md), [parameters](docs/areas/parameters.md), [phasing](docs/areas/phasing.md), [point clouds](docs/areas/point-clouds.md), [property boundaries](docs/areas/property-boundaries.md), [quantities](docs/areas/quantities.md), [rebar detail](docs/areas/rebar-detail.md), [schedules](docs/areas/schedules.md), [scope boxes](docs/areas/scope-boxes.md), [shells](docs/areas/shells.md), [site](docs/areas/site.md), [views and graphics](docs/areas/views-and-graphics.md).

`files.rs` defines the ARCH and OAS extensions listed in [README](README.md). Update the desktop, CLI, MCP and [packages](docs/areas/packaging.md) together when
changing a file type.

Plugins: [notes](crates/plugin/CLAUDE.md), [sdk](crates/plugin-sdk/CLAUDE.md), [area](docs/areas/plugins.md), one `unsafe`.

PyAddins, the user's scripts: [notes](crates/pyaddins/CLAUDE.md), [area](docs/areas/pyaddins.md); no project code.

`crates/ui-egui` (`openarchistudio-ui-egui`, a thin shell over the core; notes: [crates/ui-egui/CLAUDE.md](crates/ui-egui/CLAUDE.md); areas: [the desktop](docs/areas/desktop.md), [shortcuts](docs/areas/shortcuts.md)):

- Its module map, a line for each file, is in [crates/ui-egui/CLAUDE.md](crates/ui-egui/CLAUDE.md): a new module of the window adds its line there.

`crates/i18n` (`openarchistudio-i18n`; [notes](crates/i18n/CLAUDE.md)): embedded lookup, build-time PO compilation and the
`cargo i18n` extraction, merge and validation tools. Area: [translations](docs/areas/translations.md).

`crates/heap` ([notes](crates/heap/CLAUDE.md)) counts live allocations for the readers' memory budget.

`crates/verify` (`cargo verify`): [notes](crates/verify/CLAUDE.md). `crates/features`, `crates/window-features`: the shared libraries' features, no code: [notes](crates/features/CLAUDE.md), [the applications'](crates/window-features/CLAUDE.md).

`crates/archicad` (PLN projects read as a model; `attach` gives a session its Archicad readers): [notes](crates/archicad/CLAUDE.md).

`crates/geofetch`: [notes](crates/geofetch/CLAUDE.md), [area](docs/areas/geofetch.md).

`crates/update` (the updater; notes and its module map: [crates/update/CLAUDE.md](crates/update/CLAUDE.md); area: [updates](docs/areas/updates.md)).

`crates/assistant` (`openarchistudio-assistant`, the AI chat, which the core never depends on; notes: [crates/assistant/CLAUDE.md](crates/assistant/CLAUDE.md); area: [the assistant](docs/areas/assistant.md)): `anthropic.rs`, `openai.rs`, `gemini.rs`, `openrouter.rs` the provider clients (pure: a conversation to a request, a reply to a `Reply`); `net.rs` HTTPS to the four API hosts; `credentials.rs` the system credential store and `seal.rs` optional passphrase encryption; `tools.rs` the model's tools, run through `bridge::run`; `chat.rs` the turn loop on a `Session`; `testing.rs` a fake network. The Classification Manager asks through `complete` too.

`crates/cowork` (`openarchistudio-cowork`, Co-Work's transport, which the core never depends on; notes: [crates/cowork/CLAUDE.md](crates/cowork/CLAUDE.md); area: [Co-Work](docs/areas/cowork.md)); its module map is in its notes.

`crates/dwg` (`openarchistudio-dwg`, the DWG bridge, which the core never depends on; notes: [crates/dwg/CLAUDE.md](crates/dwg/CLAUDE.md); area: [CAD import](docs/areas/cad-import.md)): a DWG as the DXF the core reads, through acadrust (MPL-2.0, unmodified), in a child process of the app.

`crates/ui-rune` (Rune, not shipped yet): [notes](crates/ui-rune/CLAUDE.md), [area](docs/areas/rune-ui.md), [tools](docs/areas/rune-ui-tools.md), [dialogs](docs/areas/rune-ui-dialogs.md), [properties](docs/areas/rune-ui-properties.md), [views](docs/areas/rune-ui-views.md), [objects](docs/areas/rune-object-editor.md).

`apps/openarchistudio` (the desktop: `main.rs`, `startup.rs`: the log and graphics fallback) and `apps/openarchistudio-cli` (`main.rs`; `mcp.rs` the MCP server; `pyaddins.rs` PyAddins; `window.rs`: `mcp --connect`; `screenshot.rs`); notes: [apps/CLAUDE.md](apps/CLAUDE.md). More: `packaging/` (installers: [packaging](docs/areas/packaging.md)), `docs/` (design notes), `.github/workflows/` (CI on every pull request, and the release).

## Keep the agent docs layered

This file holds the rules, checks, conventions and map, and stays under 3,000 words (the `agent_docs` test in `crates/core` fails past that). A feature's detail goes in `docs/areas/<area>.md`, or in the crate's `CLAUDE.md` when it concerns the whole crate, and the map names it. A feature adds its paragraph there, never here; a module adds a line to the map; an area's write-up moves with its code. Move text, never delete what is still true.
