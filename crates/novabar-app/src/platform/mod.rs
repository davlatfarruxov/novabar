//! Platform layer: one API, a Win32 implementation and a portable fallback.
//!
//! The fallback exists so the UI and runtime can be developed and smoke-tested
//! on non-Windows machines; NovaBar's shipping target is Windows.

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::*;

#[cfg(not(windows))]
mod fallback;
#[cfg(not(windows))]
pub use fallback::*;
