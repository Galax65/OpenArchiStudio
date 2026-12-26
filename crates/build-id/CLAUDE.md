# openarchistudio-build-id

`BUILD`, the identity of a build: a central folder lets only programs of the same build work on it ([worksharing](../../docs/worksharing-agents.md)).

- `build.rs` makes it of the Git commit, and of the sources in `SOURCE_INPUTS` where they differ from it. In an archive and in local
  tests (`OPENARCHISTUDIO_TEST_SOURCE_ID`) it is the sources' fingerprint alone, so a commit builds nothing again.
- **A new crate of the core, or a folder it builds in, goes in `SOURCE_INPUTS`**: left out, two builds that write projects differently
  would take each other for the same.
- Only a program depends on it, and gives it to the core (`central::folder::identify`). The core never does, or each commit would build
  the core again.
