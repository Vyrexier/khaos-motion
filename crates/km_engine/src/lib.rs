//! Khaos Motion engine: what the desktop and the mobile app share (Vault: 75 - Mobile (Android)).
//! GPU compositor and effects, video and sound, fonts and 3D models. No editor UI here.
#[cfg(not(target_os = "android"))]
pub mod ai;
pub mod audio;
pub mod flow;
pub mod fonts;
pub mod fxgpu;
pub mod media;
#[cfg(target_os = "android")]
pub mod encode_android;
#[cfg(target_os = "android")]
mod media_android;
pub mod model;
pub mod render;
/// colors, fonts and motion shared by the desktop and the mobile UI
pub mod theme;
mod yuv;
