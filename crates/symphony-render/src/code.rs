//! Code nodes in the renderer: compile each distinct source once, then run
//! it over the picture (symphony-code).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use symphony_code::{Image, Inputs, Program};
use symphony_core::graph::CodeNode;
use tiny_skia::Pixmap;

type Compiled = Result<Arc<Program>, symphony_code::Error>;

/// Compiled programs by source. Code changes only when the artist edits
/// it, so this stays small; it's cleared if it ever grows large.
fn cache() -> &'static Mutex<HashMap<String, Compiled>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Compiled>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// The compiled program for `source`, or what's wrong with it.
pub fn compiled(source: &str) -> Compiled {
    let mut cache = cache().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = cache.get(source) {
        return found.clone();
    }
    if cache.len() > 64 {
        cache.clear();
    }
    let result = symphony_code::compile(source).map(Arc::new);
    cache.insert(source.to_owned(), result.clone());
    result
}

fn view(p: &Pixmap) -> Image<'_> {
    Image {
        data: p.data(),
        width: p.width(),
        height: p.height(),
    }
}

/// Run a code node over `image`. None when its code doesn't compile: the
/// picture then passes through unchanged.
pub fn run(
    code: &CodeNode,
    image: &Pixmap,
    more: [Option<&Pixmap>; symphony_code::MAX_INPUTS - 1],
    frame: u32,
    fps: f32,
    scale: f32,
) -> Option<Pixmap> {
    let program = compiled(&code.source).ok()?;
    let inputs = Inputs {
        image: view(image),
        more: more.map(|m| m.map(view)),
        frame: frame as f32,
        fps,
        scale,
    };
    let uniforms = program.uniform_values(&|name| code.values.get(name).copied());
    let mut out = Pixmap::new(image.width(), image.height())?;
    program.run(&inputs, &uniforms, out.data_mut());
    Some(out)
}
