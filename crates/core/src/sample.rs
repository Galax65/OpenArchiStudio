//! A small single-storey house built from commands: the demo (`openarchistudio-cli run --sample`) and
//! a test of the whole command set.

pub use highrise::highrise;
pub use tower::tower;

mod highrise;

pub mod tower;

pub const SAMPLE: &str = r#"# Sample house: 10 x 7 m, four rooms under a hipped roof and their ceilings, furnished, dimensioned and tagged, with elevations, a section, and three sheets.
new {"name": "Sample House"}
grid {"start": [0, -1500], "end": [0, 8500]}
grid {"start": [6000, -1500], "end": [6000, 8500]}
grid {"start": [10000, -1500], "end": [10000, 8500]}
grid {"start": [-1500, 0], "end": [11500, 0], "name": "A"}
grid {"start": [-1500, 7000], "end": [11500, 7000]}
# Outer walls drawn clockwise, their brick outside; their tops follow the roof once it's on.
wall {"points": [[0, 0], [0, 7000], [10000, 7000], [10000, 0]], "closed": true, "type": "Exterior - 300mm"}
wall {"points": [[6000, 0], [6000, 7000]], "type": "Interior - 100mm"}
wall {"points": [[0, 4000], [6000, 4000]], "type": "Interior - 100mm"}
wall {"points": [[6000, 3500], [10000, 3500]], "type": "Interior - 100mm"}
# Doors and windows of library objects (geometry, plan swing, glass), and three of its own plain types.
object_place {"at": [2000, 0], "object": "Single Door", "variant": "900 x 2100", "flip_facing": true}
door {"at": [4500, 4000], "type": "Single 800 x 2100"}
object_place {"at": [6000, 1750], "object": "Single Door", "variant": "800 x 2100", "flip_hand": true}
door {"at": [6000, 5250], "type": "Single 800 x 2100", "flip_facing": true}
object_place {"at": [4300, 0], "object": "Casement Window", "variant": "1200 x 1500"}
object_place {"at": [3000, 7000], "object": "Casement Window", "variant": "1200 x 1500"}
object_place {"at": [8000, 7000], "object": "Fixed Window", "variant": "1200 x 1500"}
window {"at": [10000, 5250], "type": "Fixed 600 x 900"}
window {"at": [8000, 0]}
floor {}
roof {}
modify {"ids": [100007, 100008, 100009, 100010], "attach_top": 100024}
room {"point": [3000, 2000], "name": "Living"}
room {"point": [1500, 5000], "name": "Kitchen"}
room {"point": [8400, 4200], "name": "Bedroom"}
room {"point": [7600, 2600], "name": "Study"}
# Overall sizes outside the walls, the grids' spacing, and every door and window tagged.
dimension {"refs": [[-150, 3500], [10150, 3500]], "at": [5000, -1300]}
dimension {"refs": [[5000, -150], [5000, 7150]], "at": [10900, 3500]}
dimension {"refs": [[0, 8000], [6000, 8000], [10000, 8000]], "at": [5000, 8000]}
tag {}
# The four building elevations, and a section across the living room and the study, looking north.
elevation {}
section {"start": [-1500, 3000], "end": [11500, 3000]}
# Two sheets: the ground floor plan, and the section with two of the elevations.
sheet {"name": "Ground Floor"}
place {"sheet": "A101", "view": "Level 1"}
sheet {"name": "Section and Elevations"}
place {"sheet": "A102", "view": "Section 1", "at": [120, 215]}
place {"sheet": "A102", "view": "South", "at": [120, 110]}
place {"sheet": "A102", "view": "East", "at": [300, 160]}
# A note and a spot elevation on the ground floor, the room schedule beside its plan, and the 3D view on a sheet of its own.
text {"text": "Oak floor", "at": [6300, 900]}
spot {"at": [1000, 1000]}
place {"sheet": "A101", "view": "Room Schedule"}
sheet {"name": "3D View"}
place {"sheet": "A103", "view": "{3D}", "scale": 75}
# A ceiling in every room, 2600 mm up, tiled in the kitchen.
ceiling {"point": [3000, 2000]}
ceiling {"point": [3000, 5500], "type": "Tile 600 x 600"}
ceiling {"point": [8000, 5250]}
ceiling {"point": [8000, 1750]}
# Furniture from the project's objects: a sofa; a dining table, its chairs and a base cabinet; a bed and a wardrobe; a desk and its chair.
object_place {"object": "Sofa", "variant": "2000 x 900", "at": [3000, 3950]}
object_place {"object": "Table", "variant": "1200 x 800", "at": [4300, 5900]}
object_place {"object": "Chair", "at": [4000, 5225], "angle": 180}
object_place {"object": "Chair", "at": [4600, 5225], "angle": 180}
object_place {"object": "Chair", "at": [4000, 6575]}
object_place {"object": "Chair", "at": [4600, 6575]}
object_place {"object": "Base Cabinet", "variant": "1800 x 600", "at": [1200, 6850]}
object_place {"object": "Bed", "variant": "1600 x 2000", "at": [8000, 6850]}
object_place {"object": "Wardrobe", "variant": "1200 x 600", "at": [6050, 4200], "angle": 90}
object_place {"object": "Desk", "variant": "1400 x 700", "at": [9850, 1500], "angle": -90}
object_place {"object": "Chair", "at": [8875, 1500], "angle": 90}
"#;
