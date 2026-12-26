# Object source format

Keep the versioned source mapping shared between all object readers, the editor and export. Preserve the object ID, localized names, variant keys, input IDs and nested references. Changes to persisted fields require an explicit migration. The version fingerprint is for comparisons. It provides no authenticity guarantee.

Use the [original built-in objects](../model/objects) and the [object and package workflows](../core/tests/integration/object_variants.rs) when changing the mapping. Validate the resulting definition with the project model before installation.
