//! Nothing to make: Cargo builds the libraries of the procedural macros with these features only where a build script asks for them.
use fastrand as _;
use proc_macro2 as _;
use quote as _;
use syn as _;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
}
