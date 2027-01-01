# Built-in finish tiles

These six new original base-colour maps were generated for OpenArchiStudio with GPT Image.
No vendor image, library or translation was used as input. They are distributed with the project.
Each JPEG is 1024 × 1024 px. Repeats are given in millimetres, width first.

| File | Repeat | Surface |
|---|---|---|
| clinker.jpg | 1040 × 1050 | Kiln red, four brick lengths and fourteen courses in running bond |
| birch.jpg | 1220 × 1220 | Rotary-cut birch veneer |
| oak.jpg | 1800 × 1200 | Honey oak boards |
| walnut.jpg | 1800 × 1200 | Smoked walnut boards |
| ash.jpg | 1800 × 1200 | Whitewashed ash boards |
| terrazzo.jpg | 900 × 900 | Almond terrazzo with stone chips |

A project stores an immutable tile key for these exact files. New artwork must get its own key.
The renderer loads pixels on demand. A shared `.oasassets` includes the actual JPEG.
