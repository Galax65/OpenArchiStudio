<img src="assets/app-icon/openarchistudio.svg" width="72" height="72" alt="">

# OpenArchiStudio

OpenArchiStudio is a free, open-source desktop BIM editor written in Rust. Draw a floor plan, inspect the building in 3D, then place plans, sections and schedules on sheets and print them to PDF. All of these views share one model.

This independent fork of [BIMCraft](https://github.com/IPedrax/BIMCraft) aims to make everyday drafting and documentation familiar to architects who work in Archicad. The desktop, command line and MCP server share the same engine.

**Pre-release.** Keep your originals and work on copies. The native `.arch` format may change between builds.

![OpenArchiStudio in dark mode with a two-storey house, the design tools and the project navigator](docs/images/editor.png)

| Floor plan | Print layout |
| --- | --- |
| [![Floor plan with room areas, furniture and section markers](docs/images/floor-plan.png)](docs/images/floor-plan.png) | [![A3 sheet with a floor plan, three sections and a door schedule](docs/images/layout.png)](docs/images/layout.png) |

## Try it

Install Rust 1.95 or newer, Cargo and a linker for your platform. From the repository root, build the desktop and open the sample house.

```sh
cargo run --locked -p openarchistudio -- --sample
```

Open **3D** in the Navigator, then return to **Level 1**. Move a wall and check the same change in a section. Run without `--sample` to start a new project or open a file.

To generate the apartment shown above and print its sheet, run these commands from the same directory.

```sh
cargo run --locked -p openarchistudio-cli -- run --script samples/starter-apartment.txt --save target/apartment.arch --save target/apartment.pdf
cargo run --locked -p openarchistudio -- target/apartment.arch
```

[More examples](samples/README.md) · [Features and limitations](docs/status.md) · [Roadmap](ROADMAP.md) · [Development](CLAUDE.md) · [Руководство на русском](docs/editor.ru.md)

## File exchange

Use IFC for model exchange and DWG or DXF for drawings. **Experimental PLN import** reads a subset of Archicad 27 and 30 data offline. Open a copy with **File → Open** and save it as `.arch`. Check the import report, openings, objects and quantities before relying on the result. There is no PLN export. See [import coverage](crates/archicad/README.md).

## Origins and license

We use workflows and printed results, including comparisons of PDF sheets, as references. The Rust importer reads user-supplied files. OpenArchiStudio includes no Archicad application code or Graphisoft object libraries. Archicad is a registered trademark of Graphisoft. This project is independent of Graphisoft and has no affiliation with or endorsement from it.

The code is available under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice. Copyright belongs to IPedrax, the BIMCraft contributors and the OpenArchiStudio contributors for their respective work. See [NOTICE](NOTICE) for attribution and separate terms covering third-party components, fonts and assets.
