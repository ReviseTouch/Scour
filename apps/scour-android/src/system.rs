//! What the system does for the window: where its files go, which language
//! it speaks, opening an address, a web search, the clipboard, and the one
//! request to the network — suggestions, when the person turned them on.
//! On a phone through Java; on the desktop, enough to see the face work.

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub(crate) use android::*;

#[cfg(not(target_os = "android"))]
mod desk;
#[cfg(not(target_os = "android"))]
pub(crate) use desk::*;
