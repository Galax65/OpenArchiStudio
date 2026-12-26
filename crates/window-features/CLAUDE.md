# openarchistudio-window-features

No code: what [crates/features](../features/CLAUDE.md) does for the libraries of the core, for those the applications add (the
window's Windows bindings, the plugins' sandbox). Only tests depend on it. A feature that `cargo verify` reports as missing goes
here when no crate of the core links the library, else there.
