# Annotation objects

An object of category `annotation` is two-dimensional: lines, arcs, dots, fills, text and labels in its
own millimetres. In a project it is placed as an `Annotation` element on a sheet or on a flat view: a
level plan, a ceiling plan, a section or an elevation. It is absent from {3D}, IFC and GLB, and
schedules do not see it.

## `scale_with_view`

The `scale_with_view` flag is an object field, on by default. It sets what an object unit means:

| `scale_with_view` | Object unit | A 1×1 square in a 1:100 plan | On 1:100 paper | On a sheet |
|---|---|---|---|---|
| `true` | 1 mm on paper | 100×100 mm in the model | 1×1 mm | 1×1 mm |
| `false` | 1 mm in the model | 1×1 mm in the model | 0.01×0.01 mm | 1×1 mm |

A sheet has no model scale, so both settings give one object unit = one paper millimetre. Changing a
view's scale redraws its instances: with `true` their paper size stays the same, with `false` their
model size does.

## Commands

```text
object {"name":"Table","category":"annotation",
        "parameters":[{"name":"Width","kind":"length","value":120},
                      {"name":"Height","kind":"length","value":48},
                      {"name":"C1","kind":"text","instance":true,"value":""}],
        "types":{"Standard":{}},
        "symbols":[{"fill":{"rings":[[[0,0],["Width",0],["Width","Height"],[0,"Height"]]],"type":"Masking"}},
                   {"line":[[0,0],[0,"Height"]]},
                   {"text":{"at":[2,"Height / 2"],"height":2.5,"value":"{C1}"}}]}

annotation {"object":"Table","variant":"Standard","sheet":"A101","at":[20,220],
            "values":{"C1":"1  Screw 8×220"}}

annotation {"object":"Table","variant":"Standard","view":"Level 1","at":[0,0]}
```

`annotation` takes exactly one of `sheet` and `view`. `at` is in the view's own terms: paper
millimetres on a sheet, plan millimetres in a plan, along the line and up in a section or an
elevation. `modify` changes `at`, `angle`, `mirrored`, `type` and `params`; `move`, `rotate`,
`mirror`, `delete` and copy/paste work as they do for `text` in the same view.

## Symbols

- `line`, `arc` — the project's line style in `style` (`Thin Lines` by default); a circle is an `arc`
  from 0 to 360°.
- `fill` — closed `rings` (a ring inside a ring is a hole), the project's fill type in `type`
  (`Masking`, `Solid Black`, a hatch). A mask hides the model under it, not other annotations.
- `text` — a `{Parameter}` label; `text_type` is one of the object's text types (below), `align` (`left`, `center`,
  `right`) and `valign` (`top`, `middle`, `bottom`) where its point is in its lettering, `wrap` the wrap width and `angle`
  its Rotation, degrees counter-clockwise, each a number or a formula in object units. Without `text_type` the object's
  stroke lettering is used at `height`, as before.
  A label lists its `parts`, as Revit's Edit Label does: each `{parameter, prefix?, suffix?, sample?, break?}`, the
  parameter one of the object's (up to 32 parts; words on one line, without braces). Parts on a line are joined by a
  space, and `break` starts the next one on a line of its own; a part whose parameter says nothing is left out, its
  prefix and suffix too. The Object Editor draws, as Revit's, each part's `sample`, else its parameter's name, and a label
  of no part `<Label>`, so it is seen and picked (`ObjectDefinition::samples`, never kept in a file). The
  `object` command gives a label with parts its `value` as their `{Parameter}` text (`ObjectDefinition::settle_labels`), which a
  build from before parts letters the same, so a file with parts needed no new `format`. A parameter's rename follows into
  its parts.
- `dot` — a filled dot.

## Text types

An annotation object holds text types of its own (`text_types`, `{name: {font, size, bold, italic, underline, width_factor,
color, border, border_offset, border_pen}}`, the fields of the project's `text_type`), as Revit's annotation objects hold
theirs. A text's `text_type` names one; a name the object hasn't is the project's (`ObjectDefinition::text_type`), so an object made
before objects had text types still letters as it did. The type is what the project's text type is to a note: the font,
the size (capitals' height, which is the text's height), bold, italic, underline, width factor, colour and the border round
it. The text keeps what a note keeps: where it stands, what it says, its alignment, wrap and Rotation, and Visible. The
object's types stay the object's when it is loaded, so an object letters the same in any project; the project's text
types are never changed by it. `ObjectDefinition::check` refuses more than 64, a name blank, on more than one line or with spaces
round it, and a type a note couldn't be lettered in, whatever the object's category. The `object` command's `text_types`
replaces the whole map.

An object file that holds text types opens in a build from before them with the field left out and a warning naming it, and
its texts are lettered in the project's text types of the same names, or in the object's stroke lettering at their height,
which the Object Editor keeps the same as the type's size.

## Object editor

`File > New > Object > Generic Annotation` opens a paper plan: an annotation object has no {3D},
ceiling or elevation tabs. The plan's frame is `Width × Height` (100 × 50 mm by default), so a line
across the canvas stays a line in paper millimetres, not in model metres. **Scale with View** is in
Object Category and Parameters. Forms, connectors and adaptive tools are unavailable for an
annotation object: it is two-dimensional.

The category is called **Generic Annotation** everywhere: New Object, the Project Browser and the
object document's title.

In Annotate:

- **Line** — click its points in the plan; Enter or a double-click ends it.
- **Arc** — the first click sets the start, the second the end, the third a point the arc passes
  through; the centre and radius are computed. The start, middle and end are grips: drag one and the
  arc is rebuilt through the other two.
- **Text** — a click places a text in the text type new texts take and opens it for writing where it stands, as a
  project's note is: typing writes, Shift+Enter breaks the line, Enter, Esc or a click outside finishes, and a new text
  left empty goes. A double click on a text opens it again, its whole text selected; one written over and left empty says
  what it said. The view letters it in its type as it is typed, and the whole writing is one step of the object's Undo. A
  label and a text in the object's own lettering are edited in Properties. Its alignment, wrap and
  Rotation are in Properties.
- A selected text is lit as a project's selected element is: its own lettering drawn again in the selection's colour
  (`render::annotation_symbols`). It is picked and boxed by what its lettering takes in its type, turned with it
  (`render::annotation_label_corners`), wherever its alignment puts it.
- **Label** — a click places a label in the text type new texts take and opens **Edit Label** on it
  (`editor/edit_label.rs`), as Revit's does: parameters on the left (Category Parameters, each with its kind), the
  label's parts on the right (Label Parameters: Parameter Name, Prefix, Sample Value, Suffix, Break; the Sample Value
  field greys its parameter's name, what is shown until it has one), Add (→) and Remove (←) between them, a double click
  on a parameter adding it, and Move Up and Move Down under the parts. The left lists, by its drop-down, the object's
  parameters, the open project's (Project Parameters: one made there needs no dictionary), a dictionary the project has
  loaded, or a Dictionary File (a `.bimparams`, table or shared parameters file, its path typed or browsed for). One
  taken from the project or a dictionary comes into the object as a shared parameter of the same GUID, so a project fills
  it in; added again, it is the one the object has, and one named as a parameter of the object's own is refused.
  **New Parameter…**, offered while the object's parameters are listed, makes one of the object's (a name, its kind, Type or Instance) and picks it. OK with no part is
  refused, saying so; Cancel takes a new label away. A double click on a label, and **Edit…** in its Properties (where a
  text has its Text field), open it again; the whole visit is one step of the object's Undo. An older object's
  `{Parameter}` text opens as the parts that say the same (`Label::parts_of`), and one parts can't say stays a text.
- A selected text's or label's Properties start, as a note's in a project, with its **Type Selector** (the object's text
  types; the one picked is what the next text takes) and **Edit Type**, which opens Text Type Properties on the object's
  own type: the project's dialog, its Duplicate, Rename, OK and Apply changing the object's draft, not the project, and the
  whole visit one step of the object's Undo. A text in one of the object's types has no Height of its own. Opened, an object
  takes in as its own the project's text types its texts name, and an object with none the project's default text type, so
  a new Generic Annotation object starts with the type the project's notes are written in.
- **Dot** — a click places a dot; it is drawn as a disc (1 mm radius by default).
- **Filled Region** — click the contour's corners; the first corner again or Enter closes the fill.
- **Masking Region** — the same with the `Masking` type: it hides the model under it.
- A filled region's boundary is invisible in a project (as in Revit); the object editor shows it as
  a dashed hint. That line never reaches the object, a sheet or the project.

Drawing uses the same snaps as the project: endpoints, midpoints and intersections of symbol and form
lines, reference planes and lines, guides from the previous point, Shift and the snap marker. The
object editor has its own **Manage > Snaps**: object snaps, angles, alignment guides, tolerance and
snapping are configured for this object and are not overridden by the project's settings after the
first change.

**Guides from grids** is about structural grids only, not a coordinate grid. The snap engine
otherwise rounds a free point to 10 mm, which is far too coarse in an object, so its Snaps has a
separate **Snap to coordinates** with a **Step** in millimetres. The step is **1 mm** by default and
the switch is off: with nothing to snap to, a point follows the cursor exactly. Turn it on to round
free points to the chosen step.

Symbols in the plan are selected by clicking and moved by dragging. The selected symbol shows its
grips: every point of a line, every corner of each ring of a region (both Filled and Masking), and
the start, middle and end of an arc. Drag a grip to change only it, or the symbol as a whole to move
all its grips. The selected symbol's Properties are shown in Properties. A label naming a parameter
the object does not have no longer blanks the view: it draws `{Parameter}` as a placeholder, and
Properties shows a red message listing the parameters that exist, under the Text field.

**Move, Copy, Rotate, Mirror, Measure and Create Similar** in this branch are PR #598's tools; there
are no copies of them here. Annotation symbols take part in its selection (click, box, highlight),
and Move/Copy carry the rings of a Filled or Masking Region too. Rotate, Mirror and Scale of symbols
behave as #598 defines them; there are no annotation-specific variants of those tools.

## Used as a section's, an elevation's, a level's or a spot's head

A heading type (`SectionType`, `ElevationType`, `LevelType`, `SpotElevationType`) may name an annotation object in
`heading.object`, with an object variant, an offset in paper millimetres and a map of parameter links. The type builds the object's
instance values from the view it belongs to: `Title ← {name}`, `Mark ← {number}`, `Name ← {name}`, `Elevation ← {value}`,
`Value ← {value}`, plus `{type}`, `{scale}` and the whole built-in `heading_text`. The object draws at the section's ends,
the elevation's mark, the level's line end or the spot's point, and the built-in mark is not drawn. The object's **Text
Rotation** list chooses **Upright** (labels stay horizontal, left to right, top to bottom), **Rotate with Object** (labels turn
with the symbol but a half-turn is flipped back so they read) or **Follow Object** (labels turn exactly with it). A missing
object, type or parameter is an error in `Model::check`; the drawing falls back to the built-in head.

The Ukrainian technical standard (ТЗ-054) owns four such objects as its data: `UA – Section Head` (`Title`, `Mark`),
`UA – Elevation Head` (`Title`, `Mark`), `UA – Level Head` (`Name`, `Elevation`) and `UA – Spot Head` (`Value`), each with a
text parameter (`instance: true`, `kind: "text"`) and a label that reads it. Its types bind them as `Title ← {name}`,
`Mark ← {number}`, `Name ← {name}`, `Elevation ← {value}` and `Value ← {value}`. Applying the standard creates an object it
does not find; an object of the project's with the same name is never replaced (the built-in head is drawn instead), while a
copy of the standard updates the objects it owns. Renaming the standard renames its objects and every heading that names one.

## Styles an object carries

An object carries its own line styles, line patterns, fill patterns and filled region types (`line_styles`, `line_patterns`,
`fill_patterns`, `region_types` of the `object` command, each map replaced whole; `object/styles.rs`), as Revit's does:

- **Loaded**, the ones its symbols use come into the project, with the patterns those name. A name the project has
  already keeps the project's, which the object is then drawn in; where the object's own differs, the command's
  `warnings` say so. What nothing of it uses stays in the object.
- **In the Object Editor**, Properties picks a line's or an arc's Line Style and a fill's Fill Type in drop-downs of the
  object's own and the project's. Save, Favorites and Load into Project keep a copy of each of the project's it uses
  (`styles::keep_used`), so the object takes them to another project. Its canvas draws it in its own, over the
  project's of the same name (`styles::lay_over`).
- Each is checked as a project's is, at most 256 of a kind. A style's pattern it doesn't carry is the project's, which
  the project's check reads once it is loaded.

## Title blocks

A title block object (`"category": "title_block"`, Title Blocks in the editor) is drawn as an annotation object is: symbolic
lines, text, labels and filled regions, 2D, its millimetres the paper's, its 0,0 the paper's bottom left corner. It is never
placed as an annotation symbol (`is_annotation` is false for it; `is_paper` is true for both). Nothing else about it is
special: it is an object with types, as Revit's.

- **Each type is a paper**: its `Sheet Width` by its `Sheet Height`, two length type parameters every title block has,
  edited in Object Variants as any object's. Another size is another type (New Type, then its width and height). A side under
  100 mm or past the longest a sheet takes is refused, in Object Variants as by the `object` command. Formulas and labels read
  them, so a border drawn at `Sheet Width - 10` follows every type.
- **Options** (`options` of the `object` command, Object Category and Parameters in the editor): `drawing_area`, two corners
  (numbers or formulas) inside every type's paper, where a sheet's views go; `folding_marks`, on unless it says `false`.
  An object of another category is refused either.
- **The starter** (`title_block::starter`, what New Object > Title Blocks opens): one type of the open project's standard's
  default paper; reference planes Sheet Right and Sheet Top on the paper's right and top edges, each held by a dimension
  labelled Sheet Width or Sheet Height from the centre datums (which are its left and bottom edges), so all four edges can be
  dimensioned to and snapped to; the standard's border at its margins and its title box in the border's bottom right
  corner, in Wide Lines; its drawing area the border's inside over the box.
- **The canvas** is the paper: no elevations, the view fitted to it, its edge outlined and the drawing area dashed, neither
  printed, both drawn whatever tool is on and snapped to (`ObjectDefinition::outlines`); the object's dimensions stay drawn while a
  symbol is drawn; the reference planes' names stay one size on screen at any zoom, for every paper object.
- A preview (`render {object}`) draws the type on a sheet of its own paper.
- **On a sheet** it is placed at the paper's origin, one to a sheet, and the sheet's paper is its type's; its labels read the
  sheet, the project's information and the project parameters for Sheets and Title Blocks
  ([views and graphics](views-and-graphics.md#title-blocks)). Saved as a file of another name in the Object Editor (Save As),
  the editor stores the definition in the selected OAS file. Use `object_export` to share it.

## Limitations

- The number of rows and cells of a table is fixed by the template; there are no arrays or
  repeaters.
- `title_block` remains its own mechanism; an annotation object does not replace it.
- Sheet fields in labels (`SHEET_NUMBER` and the like) are a later stage.
