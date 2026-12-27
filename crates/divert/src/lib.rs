//! WinDivert 2.2 ve birkaç Windows çağrısı için ince, güvenli katman.
//! Projedeki `unsafe` kod yalnızca burada.
#![cfg(windows)]

mod address_signal;
mod dns_cache;
mod driver;
mod ffi;
mod network;
mod process;
mod wfp;

pub use address_signal::signal_network_change;
pub use dns_cache::flush_dns_cache;
pub use driver::{device_exists, driver_state, remove_driver, DriverState};
pub use ffi::{Address, Handle, Layer, Library, DRIVER_TAKEN, FLAG_RECV_ONLY, FLAG_SNIFF};
pub use network::{connectivity, Connectivity};
pub use process::{image_path, process_ids, running, tcp_owner, terminate, udp_owner};
pub use wfp::windivert_filters;
