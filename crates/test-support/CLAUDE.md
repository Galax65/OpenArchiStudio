# Core test support

This development dependency has no model or session types. Keep assertions about the model with the tests in
[`crates/core`](../core/CLAUDE.md) and [`crates/core-tests`](../core-tests/CLAUDE.md). Changes here only need `cargo verify core` and linting.

- `src/inputs.rs` holds the sweep's reusable cases in order. Prefer literal JSON, parsed once with the core's
  `float_roundtrip` setting. Use `Generated` for Rust expressions such as integer limits or repeated strings.
  Run `cargo verify core hostile_params` after changing inputs.
- `src/lib.rs` shares a single worker implementation between callbacks. Keep the callback type erased here so
  each new closure in the core does not compile another copy of the parallel iterator. Respect the test process's
  Rayon pool size set by [the verifier](../verify/CLAUDE.md).
