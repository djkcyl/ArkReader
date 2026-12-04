//! Resource decoding shared by Android and the desktop application.

pub const DECODER_REVISION: &str = env!("ARKREADER_DECODER_REVISION");
pub const RESOURCE_REVISION: &str = env!("ARKREADER_RESOURCE_REVISION");

pub mod archives;
pub mod artifacts;
mod base_resources;

pub mod animated_ui;
pub mod api;
#[cfg(not(target_os = "emscripten"))]
mod apk;
pub mod artwork;
pub mod audio_stream;
pub mod cache;
pub mod catalog;
pub mod chapter_music;
pub mod character;
pub mod client_assets;
pub mod effects;
pub mod engine;
pub mod error;
pub mod export;
pub mod flat;
pub mod historical;
pub mod image_plan;
pub mod index;
pub mod interlude;
pub mod jobs;
pub mod materials;
pub mod media;
mod media_response;
#[cfg(not(target_os = "emscripten"))]
pub mod media_stream;
pub mod model;
pub mod music;
pub mod native_catalog;
mod net;
pub mod planning;
pub mod prefab;
pub mod progress;
mod prts;
pub mod resource_manifest;
mod runtime;
pub mod scope;
pub mod script;
pub mod search;
mod session;
pub mod source;
pub mod source_set;
pub mod special;
pub mod stamp;
pub mod storage;
pub mod stories;
pub mod story_cache;
pub mod tables;
pub mod ui;
pub mod unity;
pub mod unity_bundle;
pub mod updates;
pub mod video;
mod virtual_movie;
#[cfg(target_os = "emscripten")]
pub mod web;
