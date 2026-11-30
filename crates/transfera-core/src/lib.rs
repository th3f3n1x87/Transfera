//! # transfera-core
//!
//! Protocol-agnostic engine behind the Transfera desktop client.
//!
//! * [`vfs::RemoteFs`] is the single abstraction every protocol implements.
//! * [`backends::connect`] turns a saved [`site::Site`] into a live connection.
//! * [`transfer::TransferManager`] runs a concurrent upload/download queue.
//! * [`site::SiteStore`], [`secrets`] and [`known_hosts`] persist user data safely.

pub mod backends;
pub mod config;
pub mod error;
pub mod known_hosts;
pub mod path;
pub mod secrets;
pub mod site;
pub mod transfer;
pub mod vault;
pub mod vfs;

pub use error::{Error, Result};
pub use site::{Protocol, Site};
pub use vfs::{Entry, EntryKind, RemoteFs};
