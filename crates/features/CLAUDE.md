# openarchistudio-features

No code: the features every build gives the libraries it shares, so that Cargo builds each crate once whatever is asked for.

Cargo gives a selection of packages (`-p`, `--workspace`, an application) the features only that selection asks for. A library with
other features is another library, and so is everything over it: a check of one crate and the whole check would each keep a core of
their own. The lowest crate of the core depends on this one, which asks for the union, where the tests' `oracles` are asked for: every local build of
`cargo verify` has them and nothing that ships does, so an application's libraries have the features it uses and no more.

`every_selection_shares_the_builds_of_the_crates` (crates/verify) fails where two selections would build a crate of ours twice. A second build shows as `Compiling` of a crate that has just been built with the same settings, and `cargo verify` says so. To find the
library that differs, compare the two plans: `RUSTC_BOOTSTRAP=1 cargo test ... -Z unstable-options --unit-graph` prints every unit with
its `features` and `profile`. Cargo's `lto` for a library is not in that plan, and so not a thing to set in a profile (`ci/local-tests.toml`). Add the missing feature here, with the version the lockfile has. A procedural macro's libraries go under
`[build-dependencies]`, which Cargo counts only beside a `build.rs`.
