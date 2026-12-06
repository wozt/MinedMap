//! Native MinedMap command-line executable.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> anyhow::Result<()> {
    minedmap::cli()
}

#[cfg(target_arch = "wasm32")]
fn main() {
    // The native CLI is not a WASI plugin. Build the library or render_probe instead.
    panic!("Use the MinedMap library on WASI targets, not the native CLI");
}
