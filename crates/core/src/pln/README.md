# Native Archicad PLN import

OpenArchiStudio reads a subset of Archicad 27 project records offline. Use **Open PLN** to start a new unsaved project, or **File → Import PLN into Project** for one undoable insertion. Save a working copy as `.arch`. Both paths build a model in a private Rust session. The source file is read-only. No external reader, Archicad installation, script interpreter or CLI process is involved.

## Compatibility

- `rof.rs` validates the observed ROF FDB root, directory, allocations, class table, GUIDs and nested QuickLZ level 1 blocks. It reads allocations in disk order without loading the entire file. A single allocation is limited to 128 MiB, a group to 256 chunks of at most 1 MiB and a decoded record to 64 MiB. Both decoding passes have a work budget based on packed data. The reader checks available memory, cancellation and a million-record ceiling. Unrecognised classes are skipped. Inconsistent links or unsupported geometry can stop the import.
- `mod.rs` resolves signed storeys and project materials. Supported constructions include basic straight walls with a reference line and base offset, polygonal slabs with closed holes, vertical columns, beams, four-sided roofs and two-run stairs of the observed layout. The private import session preserves source GUIDs on supported elements and validates the whole result before replacing the current project. Check the `open` reply's `compatibility` object for record classes, omitted elements and approximations.
- `solids.rs` reconstructs convex morphs with the observed vertex and face tables. Matching caps and side faces produce parametric extrusions. Other supported solids retain a triangulated form.
- `families.rs`, `openings.rs` and `objects.rs` use numeric descriptors, placements and surface references. Frames, leaves, furniture and plumbing fixtures are approximations. Curved openings keep a rectangular wall cut. Unsupported objects can appear as bounding boxes. An unverified placement may contribute only a size type. Stair parts and markers are excluded from free placements.
- `paper.rs` follows the navigator's layout nodes to their databases, groups sheets into subsets and reads the linked master paper dimensions. Where the link is missing it estimates paper from ISO names and geometry. Duplicate numbers retain the source value in the sheet's information. Master graphics, text and placed views are partial. Inspect layouts and dimensions before relying on them.

- `content.rs` reads paper coordinates, paragraph line ends in UTF-16, base font, angle, alignment and placement. Line breaks are retained in native notes. Mixed styles, letter spacing, automatic fields and leader marks remain partial. Direct PNG figures share resources by source ID and keep independent placements. The `image` command also accepts `sheet` for ordinary projects.

- `stored.rs` opens compressed embedded drawing data in bounded chunks and extracts length-prefixed JPEG, PNG and single-page PDF sources. Frames are normalized to the source, with blank outer margins clipped. Shared master pictures follow the master assignment. Rotated placements, multi-page PDF selection and updating an external file remain unsupported. Only image codecs and the existing PDF reader process the bytes.

Textures, external libraries and GDL programs are unresolved. A successful read does not guarantee complete geometry or compatibility with other versions.

## Provenance

The Rust implementation follows the local prototype based on the [ROF overview](https://www.innerscene.com/tools/pln-file-format), [QuickLZ level 1 format notes](https://github.com/ReSpeak/quicklz/blob/master/Format.md) and observations of local project records. The family profiles are independent constructions. Initial research included inspection of a separately installed library and comparisons in the authoring application. The trial library indexer and its output were discarded. This was not a certified clean-room process.

No project, third-party library, script, texture, generated catalogue or extracted asset is included. Review the applicable [Graphisoft agreement](https://www.graphisoft.com/legal/license-agreements/archicad), particularly section 5.1, the terms of supplied content and the project's provenance rules before distribution. No permission to redistribute library content is assumed.
