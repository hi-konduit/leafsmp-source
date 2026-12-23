//! leafmail: server-side pigeon/bat mail with COD escrow for Horizon.
//! `core` is host-free and tested natively; `adapter` (wasm32 only) wires it
//! to Horizon's `horizon-server-mod` world.
pub mod core;
pub mod ux;

#[cfg(target_arch = "wasm32")]
mod adapter;
