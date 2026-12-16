//! The only ifm crate allowed to call Windows APIs or perform filesystem access.

pub mod disk;
pub mod fsops;
pub mod gpu;
pub mod system;
