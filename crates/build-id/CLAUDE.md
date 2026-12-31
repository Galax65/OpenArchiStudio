# openarchistudio-build-id

`BUILD`, the identity of a build: a central folder lets only programs of the same build work on it ([worksharing](../../docs/worksharing-agents.md)).

- `build.rs` makes it of the Git commit, and of the sources in `SOURCE_INPUTS` where they differ from it. In an archive and in local
  tests (`OPENARCHISTUDIO_TEST_SOURCE_ID`) it is the sources' fingerprint alone, so a commit builds nothing again.
- The [BIMCraft pin](../../docs/bimcraft.md) is a single Git entry. The source fingerprint also covers the upstream
  manifests, library sources, assets and translations used in the build. Include any new build inputs in that list.
- **A new crate of the core or of the Archicad reader, or a folder one builds in, goes in `SOURCE_INPUTS`**: left out, two builds that write
  projects differently would take each other for the same. `the_identity_of_a_build_covers_all_that_reads_and_writes_a_project` (crates/verify)
  fails for one left out.
- Modules of tests (`tests.rs`, `x_tests.rs`, `tests/` in a `src`) are not in it: an edit of one builds no program again.
- Only a program depends on it, and gives it to the core (`central::folder::identify`). The core never does, or each commit would build
  the core again.
