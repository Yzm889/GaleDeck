//! GaleDeck — lightweight performance control for Dell G-series laptops.
//!
//! The crate is split into a hardware-independent core ([`domain`], [`config`],
//! [`agent`]), platform backends ([`backend`]) and a native Win32 front-end
//! (`gui`). All unsafe platform calls are confined to `backend::windows` and
//! `gui::gdi`.

pub mod agent;
pub mod backend;
pub mod config;
pub mod domain;
pub mod memory;
pub mod policy;
pub mod smart;
#[cfg(windows)]
pub mod tcc_probe;

#[cfg(windows)]
pub mod gui;

pub use agent::{spawn_worker, Command, Event, WorkerHandle};
pub use backend::{Backend, MockBackend, RealBackend};
pub use config::{AppPaths, Config};
pub use domain::*;
