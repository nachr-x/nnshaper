#[cfg(target_os = "macos")]
pub mod ffi;
#[cfg(target_os = "macos")]
pub mod process;
#[cfg(target_os = "windows")]
#[path = "windows/process.rs"]
pub mod process;
pub mod protocol;
