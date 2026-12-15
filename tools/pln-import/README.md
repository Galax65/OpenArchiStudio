# Experimental offline PLN conversion

This standalone Python 3.10+ tool reads a narrow set of Archicad 27 project records. It generates native BIMCraft commands for the supported elements, with an OBJ fallback for decoded solids that cannot be represented as extrusions. The reader stays separate from the core. The desktop has an optional bridge for local review.

## Open in the desktop app

Build the desktop and CLI from this branch. On Windows, `python -I .\OpenArchiStudio.pyw` configures the converter for the local debug build. To configure trusted absolute paths manually, run these commands from the repository root in PowerShell.

```powershell
$env:BIMCRAFT_PLN_PYTHON = (Get-Command python.exe).Source
$env:BIMCRAFT_PLN_READER = (Resolve-Path tools/pln-import/convert.py).Path
$env:BIMCRAFT_PLN_CLI = (Resolve-Path target/debug/bimcraft-cli.exe).Path
& .\target\debug\OpenArchiStudio.exe
```

File > Open includes Archicad PLN when these three files are available. An input PLN may also be passed as a command-line argument. Use trusted local projects. The app runs the reader and CLI in a temporary directory on a worker thread. A successful import opens the 3D view of a new project. Use Save As to keep a BIMC file. Cancellation and conversion errors leave the current model in place. The command-line tool below remains useful for diagnostics and permanent intermediate files.

## Run locally

Use a trusted project you are entitled to process. Run in this directory with a new output directory. The inventory reads metadata without generating geometry.

```powershell
python -X utf8 inventory.py "D:\models\input.pln"
python -X utf8 convert.py "D:\models\input.pln" "D:\models\imported" --cli "..\..\target\debug\bimcraft-cli.exe"
```

Without `--cli`, the result is a JSON description, an editable command script and any necessary fallback meshes. Run the script from the output directory so that its relative mesh paths resolve. With the CLI, the converter builds a new model.bimc and exports model.ifc and model.glb. Only the BIMCraft project preserves all native edit operations and sheet views.

## Converting instances without a family catalogue

The input is the project, including its links, geometry and selected numeric values. The output contains BIMCraft family definitions, types and placements. The converter builds the definitions from the available evidence. Part names, library identifiers, the installed language and a list of supported products are not inputs to geometry selection. The project still needs to match the observed binary record layout.

* For doors and windows the importer reads project-side numeric panel tables, lining dimensions, grid offsets, leaf proportions and selected finish indices. It builds rectangular frames, sashes, lights, transoms, casings, rounded heads or leaves and binds dimensions, split ratios and materials to native family parameters. A missing or inconsistent table yields a clearly labelled hosted size proxy with a reason in the JSON file.
* For decoded solid geometry it looks for two congruent, axis-aligned end faces with corresponding side faces. A match produces a native extrusion with three extents and proportional sketch coordinates. These are morphs in the sample, separate from the library references. Other decoded bodies retain the mesh path.
* Free object records are joined to the storey, placement and plan envelope. The plan envelope helps center a family whose original anchor might be a corner. Rotation and reflection come from the placement. Shape selection uses numerical project fields, including sanitary subtype, seat height, cabinet features, bed and table parameters. The importer independently constructs an approximate component in the plumbing, furniture, casework or generic category. Each such item has a `design` and `conversion: parametric-approximation` in JSON.
* With a valid placement but no known structural descriptors the result is a visible box (`size-proxy`). With only usable A, B and ZZYZX values, the importer offers an unplaced size type named `PLN · Габарит`. Owned stair parts, marker records and master details are accounted for separately. The converter never places those at the origin.
* Forms with the same semantic label, parameter schema, formulas and symbols share a family. Each distinct set of dimensions, ratios and finishes gets its own type. An edit to a family type affects all its instances. Duplicate the type before editing a subset. Keep ratios ordered inside (0, 1) and leave room for frames and bars.

Inspect `model.json` at `coverage`, `occurrences`, `parts` and `items` for the conversion method, missing data and generated family/type names. Lengths are millimetres. The opening tables are observations from the project, including normalized door depths, and do not implement a general IFC schema. Panel grids and leaves are approximations. Only the observed swing conventions are drawn. Hardware, custom profiles, operating modes, arbitrary symbols and the source program's constraints are not reconstructed. As described in [Graphisoft's library part documentation](https://gdl.graphisoft.com/gdl-basics/components-of-a-libpart/), stored parameters and scripts are separate. Dimensions alone do not specify a unique solid.

## Assets

The script reads project geometry, reference links and selected numeric values. It never searches for installed library files, copies vendor textures or executes library code. The optional `--approved-image SHA256` switch stores the matching standalone project PNG as an unplaced picture. Use only for a specific image you have rights to reuse. Without this option, only the identifier and length of a detected image are reported. Surface thumbnails are skipped. The script does not infer a placement from a logo or thumbnail.

## Coverage and limits

Exercised on two Russian AC27 projects. One contained 142 hosted openings and 264 morphs. The second was a separate project created in AC27 with 8 windows, 8 doors and 40 free objects including rotated, reflected and resized placements. Independent Archicad 3D bounds were used for local comparison only. The reader does not consume any reference export. The scalar field positions, orientation, object layouts and associations are observations for these projects. There is no general compatibility claim. An unknown record layout can fail, be skipped or be interpreted incorrectly. A failed conversion can leave partial output. Do not rely on the result for construction, quantities or delivery without checking against the source.

* Straight exterior walls, level relationships, slab contours with openings, prismatic columns and beams, single-plane roof sections, two-flight stairs and convex morphs are supported in the observed configurations. The stair reconstruction counts associated riser and tread records and assumes two equal runs. The roof edge cleanup and joints are approximate.
* Storey elevations are read from the project table, including floors with no walls. Story-relative window sills are resolved against the host. A curved outline uses surrounding material inside a rectangular BIMCraft wall cut. This affects the reported depth and quantities. A sliding leaf is represented closed. Complex hardware, operating modes, plan symbols and nonrectangular cuts are partial.
* Nominal A, B and ZZYZX dimensions may exclude tanks, rails, handles and other protrusions. Fixture heights, anchors and accessories can differ from the original, in particular on corner fixtures. Some proportions are estimates. Scaling a family does not reproduce the original library constraints. Arbitrary custom objects, nonstandard anchors and other releases remain unverified.
* Surface RGB and transparency are read from project attributes. Numeric building material to surface associations are retained in JSON. The basic rendering uses appearance and does not recreate physical or thermal properties. Columns use face paint, and a slab top override leaves the base material intact.
* The layout book uses title block families, sheet records and placed BIMCraft views. Paper size is inferred from ISO names and the measured frame extents. Supported source views are a floor plan and four elevations named in Russian. Text, auto-text mappings and linework are partial. Unresolved fields, revision objects, fonts and other drawing databases are not reproduced.
* Unrecognized object classes are not a general model import. Inventory counts refer to records, including administrative data, rather than placed elements.

## Provenance and release boundary

| File | Source and implementation |
| --- | --- |
| rof.py | Original Python decoder based on the [ROF overview](https://www.innerscene.com/tools/pln-file-format), [QuickLZ level 1 format notes](https://github.com/ReSpeak/quicklz/blob/master/Format.md) and local file observations. Validates directory entries, extents, object identities, class table and expansion limits. |
| inventory.py | Counts object classes from the local project. No bundled sample or library fixtures. |
| convert.py | Measurements of project records, links, reference lines, contours and topology. Emits public BIMCraft CLI commands. |
| components.py | Independent parametric sketches from measured placements, nominal dimensions, component features and project finish references. |
| descriptors.py | Typed numeric fields and observed ownership links in local project records. |
| solids.py | Independent paired-face matching and proportional BIMCraft sketches. |
| families.py | Project instance descriptors and independent BIMCraft family profiles. Geometry of two instances was compared against an open project during research. No vendor library or parametric scripts are used at runtime. |
| materials.py | Numeric color channels, opacity, material associations and individual opt-in image handling observed in the project. |
| paper.py | Observed project-side layout databases, lines, label positions and view references. Native title blocks use BIMCraft's family and sheet API. |

The research included a local examination of a separately installed library and reference checks in the authoring application. The trial library indexer and its outputs were discarded. This is not a certified clean-room process. No project, third-party library, script, texture, generated catalogue or extracted asset is part of this source directory. Review the applicable [Graphisoft agreement](https://www.graphisoft.com/legal/license-agreements/archicad), particularly section 5.1, the terms of the supplied content and the project's provenance rules before any integration or distribution. No permission to redistribute library content is assumed.
