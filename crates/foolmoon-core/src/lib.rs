//! What every FoolMoon app shares, whatever it is written in or drawn with.
//!
//! * [`theme`]: the look. A few choices (a material, a stone, where the light comes from) worked out
//!   into colours and shadows, the same numbers in every app.
//! * [`shared`]: the files the apps keep together, written whole and one writer at a time.
//! * [`apps`]: which FoolMoon apps are on this PC, where, and in which version.
//! * [`call`]: one word to another app, "show" or "quit", without waiting for an answer.
//! * [`pipe`]: one app asking another, with a limit on how long either may take.
//! * `mesh` and `zip` (feature "mesh"): pictures of 3D models, and the list inside an archive.
//! * [`prefs`]: every app's settings in the launcher, with the app as the only writer of its own.
//! * [`paint`]: the look painted into plain pixels, for what has to be on the screen at once.
//! * [`system`]: one window per app, the battery being saved, and what a process really uses.
//! * [`focus`]: the kind of focus session running (Akıllı Odak), and what each app does for it.
//! * [`done`]: something long is over in an app nobody was looking at.
//! * [`shelf`]: the family's one shelf (Evrensel Raf): files, text and links put aside for a moment.
//! * [`handoff`]: what each app was last doing, for the notch's "go on with it" (Ay Akışı).

pub mod apps;
pub mod call;
pub mod done;
pub mod focus;
pub mod handoff;
pub mod recent;
pub mod shelf;
#[cfg(feature = "mesh")]
pub mod mesh;
pub mod paint;
pub mod pipe;
pub mod prefs;
pub mod shared;
pub mod system;
pub mod theme;
#[cfg(feature = "mesh")]
pub mod zip;

pub use theme::{Choice, Color, Finish, Look, Material, Shade, Theme, Tokens};
