# openarchistudio-features

No code: the features every build gives the libraries it shares, so that Cargo builds each crate once whatever is asked for.

Cargo gives a selection of packages (`-p`, `--workspace`, an application) the features only that selection asks for. A library with
other features is another library, and so is everything over it: a check of one crate and the whole check would each keep a core of
their own. The lowest crate of the core depends on this one, which asks for the union.

A second build shows as `Compiling` of a crate that has just been built with the same settings, and `cargo verify` says so. To find the
library that differs, compare the two plans: `RUSTC_BOOTSTRAP=1 cargo test ... -Z unstable-options --unit-graph` prints every unit with
its `features` and `profile`. Add the missing feature here, with the version the lockfile has. A procedural macro's libraries go under
`[build-dependencies]`, which Cargo counts only beside a `build.rs`.
