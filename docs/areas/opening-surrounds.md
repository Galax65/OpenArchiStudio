# Opening surrounds

What goes round a door's or a window's opening in a wall of layers: the layers that turn into its jambs, and the lintel over it.
Archicad turns a composite's skins at the jambs from the door's or the window's settings (Wall Closure); the lintel is ours.

- **The surround** is a named entry of the project, `types.opening_surround`, made by `type {category: "opening surround"}`: `outside`
  and `inside` say how many layers turn from that face in, how thick each is in the return (none: as in the wall) and how far in they
  go (none: as far as the frame); `lintel` its material, height, bearing past the masonry's hole each side and depth from the core's
  inner face. The core, from the first Structure layer on, never turns. A new project has none, and nothing changes until one is given.
- **Who has it.** `opening_surround` gives it to a type of doors or windows, the project's or an object's variant
  (`types.surround_of`, which goes with the type when that is deleted). A door's or a window's own `surround` wins: a name, `""` for
  none, left out its type's (`surround::name_of`).
- **The geometry.** The opening keeps its size and the wall's body its shape: what changes is which layer each part belongs to. The
  core steps back by the returns, so the masonry's hole is the larger. `surround::around` gives upright boxes along the wall, and
  `walls::run_on` carves them out of the wall's layers after the joins, at every height. Plans, sections, the 3D view and a section
  box's faces read only that. A lintel's layer is numbered after the type's own: read layers with `surround::layers`, not
  `Model::type_layers`, wherever a place comes from `run_on`. A turned layer's pattern runs across the wall (`Skins::turned`).
- **The frame** is found in the object's solids at a jamb, half way up (`surround::frame`), and follows `frame_offset`; an opening
  with no object has it in the wall's middle. Where layers turn from both sides, the thinner return runs on behind the frame to the
  other's, unless its depth is given.
- **Where.** Straight, upright walls of layers, unframed, with no profile, cuts or curtain grid, and rectangular openings, an object's
  void included. Any other wall or opening is left as it is.
- **Not yet.** Returns under the lintel and at the sill, the sill itself, quantities and IFC (both still read the wall's plain layers), and a fixed
  masonry hole with a smaller clear opening. Views that don't draw a wall's layers don't show it. Copied to another project, an
  opening brings its own surround, not the one its type is given.
- **The window.** Properties of a door or a window has Opening Surround (its own, By Type or None, with `…` to edit it or make one)
  and Opening Surround of Type; its Settings the first. A surround's Type Properties also open from the browser, under Objects
  (`surround_ui.rs`).

Tests: `crates/core-tests/tests/views/opening_surround_tests.rs`, `crates/ui-egui/src/tests/opening_surround.rs`.
