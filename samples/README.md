# Public sample projects

When building the CLI from source, follow the [checkout instructions](../README.md#build-from-source) first.
The packaged CLI already includes the BIMCraft libraries.

These examples build editable projects from original text inputs with the same Rust engine as the desktop. They use fictional data and the built-in library. Generation works offline with a built CLI. Run the commands from the repository root. The output under `target/` is disposable.

## Attribute library and junctions

```sh
cargo run --locked --offline -p openarchistudio-cli -- run --script samples/attribute-junction.txt --save target/attributes.arch --save target/attributes.ifc
```

In an English project the fine plan shows the 150 mm brick partition meeting the 435 mm exterior wall.
Its core (MS-30, 670) goes through the internal plaster (FN-10, 280) and stops at the reinforced concrete
(RC-10, 850). Open **Facade and slab** to see the build-up at the 300 mm slab. Check the clinker and oak
in a textured 3D view and the layers in **Assembly quantities**. In the Attribute Manager, follow the
wall's outer layer to MS-10 and its brick surface. Change the surface, undo, save and reopen the project.
The exported IFC should retain the wall and floor material layers.

## Editing and sheet navigation

From the repository root, run the core example for an office tower, a scrambled mesh and a survey.
It prints median and p95 times in milliseconds, the pick count, clipboard size and mesh counts.
Pass a native project containing a straight wall after `--` to time the same selection and copy operations on it.

```sh
cargo run --locked --offline -p openarchistudio-core --example interaction
cargo run --locked --offline -p openarchistudio-cli -- run --script samples/interaction.txt --save target/interaction.arch
cargo run --locked --offline -p openarchistudio -- --bench samples/interaction.scenario --bench-out target/interaction.json
```

The desktop scenario moves a column in 3D with sun shadows enabled, undoes the move and navigates an A1 sheet.
Check that the column and its shadow return to their original positions and the plan remains visible on the sheet.
Compare the same build profile and viewport size. Use the per-step CPU and frame times, peak memory and the
screenshots in `target/`. The project generator reports the numeric column and sheet IDs used by the scenario.

## From plan to printed sheet

```sh
cargo run --locked -p openarchistudio-cli -- run --script samples/starter-apartment.txt --save target/apartment.arch --save target/apartment.pdf
cargo run --locked -p openarchistudio -- target/apartment.arch
```

1. On **Level 1**, find the three rooms and the section markers. Open **3D** to check the partitions and openings.
2. Open **A-01** in the layout book. Compare the floor plan, three sections and door schedule with the single A3 sheet in `target/apartment.pdf`.
3. Return to the plan and move a door along its wall. Check the placement on the sheet. Undo the move and compare again. The original PDF stays unchanged until you print again.

## Choose a model

| Source | What to explore |
| --- | --- |
| [Apartment](starter-apartment.txt) | Room areas, object parameters, sections and a sheet |
| [Residential objects](residential-showroom.txt) | Different dimensions on instances of the same variant |
| [Service court](service-court.txt) | Site objects, labels and equipment |
| [Office tower](highrise.txt) | Repeated geometry, storeys and [viewport performance](../docs/performance.md) |
| [House and pavilion](birch-court/README.md) | Linked files, layers and a twelve-sheet drawing set. The build instructions and drawing labels are in Russian. |

For a single script, replace the path after `--script` and choose a new output name. Only request a PDF for a model with sheets. For example, generate the tower and export an IFC copy.

```sh
cargo run --locked -p openarchistudio-cli -- run --script samples/highrise.txt --save target/tower.arch --save target/tower.ifc
```

## Add a reproducible example

Start from an empty project. Use millimetres and fictional labels. Keep the smallest geometry that demonstrates one behaviour, such as a hosted opening.

```text
wall {"points":[[0,0],[4000,0]],"height":3000}
```

Save the command as `target/wall.txt` and run it with `--script target/wall.txt --save target/wall.arch`. Open the result and check that the wall is 4 m long and 3 m high. Add one change at a time. Use `cargo run --locked -p openarchistudio-cli -- commands` for the available operations.

For a contribution, commit the source under `samples/`, record the command and expected result here, and regenerate it from a fresh checkout. Keep generated files under `target/`. Use original content that can be shared under the project licenses. Keep client files, converted geometry, vendor objects and private test results out of examples, screenshots and commit messages. See the [contribution rules](../AGENTS.md#public-examples-and-private-tests).
