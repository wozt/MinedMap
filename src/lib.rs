//! MinedMap rendering library and native CLI entry point.
//!
//! The in-memory renderer is available without native filesystem watchers,
//! thread pools or the on-disk Pump reader, including on WASI targets.
#![warn(missing_docs)]
#![warn(clippy::missing_docs_in_private_items)]

#[cfg(all(not(target_arch = "wasm32"), feature = "jemalloc-auto"))]
extern crate minedmap_default_alloc;

#[cfg(not(target_arch = "wasm32"))]
mod core;
#[cfg(not(target_arch = "wasm32"))]
mod io;
mod util;
#[path = "core/region_group.rs"]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
mod region_group;

pub mod world;
pub mod render;
pub mod plugin_config;
#[path = "core/pump_adapter.rs"]
pub mod pump_adapter;

#[cfg(not(target_arch = "wasm32"))]
use minedmap_nbt as nbt;
pub use minedmap_resource as resource;
pub use minedmap_types as types;

#[cfg(not(target_arch = "wasm32"))]
pub use core::cli;
