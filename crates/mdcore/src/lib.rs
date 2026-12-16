//! mdcore — demo core of the cross-platform Markdown engine.
//!
//! Parse → lay out (parley for text, RaTeX for math, own block / table layout) → flat draw
//! commands for a native shell. See `docs/RESEARCH.md` for the design this spike checks.

pub mod access;
pub mod aligned;
pub mod aside;
pub mod bidi;
pub mod callout;
pub mod clock;
pub mod custom;
pub mod details;
pub mod edit;
pub mod embed;
pub mod fasthash;
pub mod ffi;
pub mod findtext;
pub mod fold;
pub mod fonts;
pub mod hide;
pub mod highlight;
pub mod html;
pub mod hscroll;
pub mod html_in;
pub mod image;
#[cfg(target_os = "android")]
pub mod jni;
pub mod layout;
pub mod linkinfo;
pub mod links;
pub mod listfmt;
pub mod longmath;
pub mod math;
pub mod maxlines;
pub mod outline;
pub mod paint;
pub mod parse;
pub mod properties;
pub mod sample;
pub mod source;
pub mod testkit;
pub mod text;
pub mod theme;
pub mod wiki;
#[cfg(target_arch = "wasm32")]
pub mod wasm;

pub use layout::Engine;
