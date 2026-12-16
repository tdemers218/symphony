//! Symphony core: the document model, kept free of UI, GPU and file IO so
//! it can be tested and scripted headless (ENGINEERING E1.2).
//!
//! - [`id`]: stable IDs (E2.2).
//! - [`doc`]: the scene document: layers, xsheet, graph, drawings, palette.
//! - [`history`]: undoable edits (E3).
//! - [`xsheet`], [`graph`], [`stroke`], [`palette`], [`anim`], [`math`]: parts.

pub mod anim;
pub mod b64;
pub mod camera;
pub mod chart;
pub mod colour;
pub mod distort;
pub mod doc;
pub mod dynamics;
pub mod filter;
pub mod graph;
pub mod guide;
pub mod harmony;
pub mod height;
pub mod history;
pub mod id;
pub mod lab;
pub mod math;
pub mod motion;
pub mod node_group;
pub mod palette;
pub mod puppet;
pub mod reference;
pub mod rig;
pub mod shake;
pub mod stroke;
pub mod tween;
pub mod warp;
pub mod xsheet;
