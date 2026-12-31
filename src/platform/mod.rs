//! Local capabilities are selected at compile time. Peer metadata stays portable.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
#[cfg(not(any(target_os = "linux", windows)))]
compile_error!("Arelius currently supports Linux and Windows");

mod process;
pub use process::execute;
