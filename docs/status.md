# What works today

OpenArchiStudio is a pre-release desktop editor. The main application uses egui. A [separate Rune interface](areas/rune-ui.md) is under development. The [roadmap](../ROADMAP.md) covers future work.

The [development preview](https://github.com/OpenArchiStudio/OpenArchiStudio/releases/tag/dev-latest) follows `dev`.
OpenArchiStudio has its own versions, project model, layers, file formats and commands. The [shared BIMCraft libraries](bimcraft.md)
provide geometry and drawing readers. To exchange a model with BIMCraft, use IFC and check which views and annotations you need to recreate.
Direct opening of BIMCraft project files is unavailable.

## Work in the editor

| Task | Available now | What to check |
| --- | --- | --- |
| [Model a building](areas/levels-walls-roofs.md) | Storeys, walls, openings, floors, roofs, stairs and rooms. Edit from the plan or inspect the model in 3D. | Check joins, cuts and room boundaries after changing wall geometry. |
| [Use library objects](areas/objects.md) | Place an object, choose a variant, edit individual parameters and reuse it in a library. | The starter collection is small. Imported definitions may have fewer editable parameters. |
| [Prepare drawings](areas/views-and-graphics.md) | Plans, elevations, sections, dimensions, view settings and sheets. Add [schedules](areas/schedules.md) and print to PDF. | Check scale, line weights, text, dimensions and sheet extents in the output PDF. Update manually refreshed drawings before printing. |
| [Review a site](areas/site.md) | Terrain, [coordinates](areas/coordinates.md), [point clouds](areas/point-clouds.md) and [linked drawings](areas/cad-import.md). | Confirm units and survey coordinates before combining files. |
| [Coordinate disciplines](areas/structure-and-mep.md) | Structural members, pipes, ducts, electrical elements and quantities. | Verify connections and takeoffs independently. |

Try the [public examples](../samples/README.md) to see a model, its views and its printed output together.

## Save and exchange

- **Native files.** Use `.arch` for projects, `.tarch` for templates and `.barch` for recovery copies. Only the current schema is supported. Preserve originals before changing builds. See [autosave](autosave.md).
- **Objects.** Use `.oas` for an object and `.oaslib` for a library. The [format guide](../tools/object-library/README.md) covers assets, parameters and library operations in Russian.
- **[Archicad PLN and PLA](../crates/archicad/README.md).** Experimental, read-only import of selected records from versions 27 and 30. Review the compatibility report for omissions and approximations. The offline reader and the optional connection to a running Archicad session are separate features.
- **[IFC](areas/ifc-exchange.md).** Import and export models. [Import coverage](areas/ifc-import.md) varies with geometry and entity type. Keep the original file for comparison.
- **[CAD and publishing](areas/export.md).** Exchange drawings through DXF and, in default builds, DWG. Print sheets to PDF or export a view as an image. A drawing export does not carry the full editable model.

## Other ways to work

The desktop, [CLI and MCP server](../apps/CLAUDE.md) use the same Rust engine. Local editing and the built-in examples work offline. [Co-Work](areas/cowork.md) shares a live session. [Folder-based worksharing](worksharing-agents.md) requires matching builds. Keep independent backups.

[Plugins](areas/plugins.md), [Python add-ins](areas/pyaddins.md), the [assistant](areas/assistant.md) and [online geographic data](areas/geofetch.md) are optional. Their runtimes, credentials and network requirements depend on the feature.
