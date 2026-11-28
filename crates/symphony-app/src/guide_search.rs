//! Search inside the guide's text (docs/manual), so a search that finds
//! few commands can still point at the section that explains it.
//!
//! The index is built once, on its own thread at start-up (the UI thread
//! only paints, ENGINEERING E6.1): every section's words, stemmed the same
//! way as search queries, sorted for binary search. Until it's ready,
//! search just doesn't look in the guide. A query then costs a few binary
//! searches per section, and the search box asks only when the query
//! changes.

use std::sync::OnceLock;

use crate::search::{query_terms, stem, synonyms};

/// One section of a page (the part before the first heading is the
/// page's own).
struct Section {
    slug: &'static str,
    anchor: Option<String>,
    title: String,
    page: &'static str,
    /// Sorted, unique stems of the section's text.
    words: Vec<String>,
    title_words: Vec<String>,
}

static INDEX: OnceLock<Vec<Section>> = OnceLock::new();

/// Start building the index in the background.
pub fn warm() {
    let _ = std::thread::Builder::new()
        .name("guide-index".into())
        .spawn(|| {
            INDEX.get_or_init(build);
        });
}

/// Build the index now (tests).
#[cfg(test)]
pub fn build_now() {
    INDEX.get_or_init(build);
}

fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            if w.chars().count() <= 2 {
                w.to_lowercase()
            } else {
                stem(w)
            }
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn build() -> Vec<Section> {
    let mut out = Vec::new();
    for page in symphony_manual::PAGES {
        for (section, text) in symphony_manual::plain_sections(page) {
            if text.trim().is_empty() {
                continue;
            }
            let (title, anchor) = match section {
                Some(s) => (s.title, Some(s.anchor)),
                None => (page.title().to_owned(), None),
            };
            out.push(Section {
                slug: page.slug,
                title_words: words(&title),
                words: words(&format!("{title} {text}")),
                anchor,
                title,
                page: page.title(),
            });
        }
    }
    out
}

/// A section that answers the query.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub slug: &'static str,
    pub anchor: Option<String>,
    /// "Section (Page)", or the page's title for its opening part.
    pub title: String,
}

fn has(words: &[String], w: &str) -> bool {
    words.binary_search_by(|x| x.as_str().cmp(w)).is_ok()
}

fn has_prefix(words: &[String], p: &str) -> bool {
    let i = words.partition_point(|x| x.as_str() < p);
    words.get(i).is_some_and(|w| w.starts_with(p))
}

/// The best sections for `query`, best first; `None` while the index is
/// still being built.
pub fn search(query: &str, limit: usize) -> Option<Vec<Hit>> {
    Some(search_in(INDEX.get()?, query, limit))
}

fn search_in(index: &[Section], query: &str, limit: usize) -> Vec<Hit> {
    let terms = query_terms(query);
    if terms.is_empty() || terms.iter().all(|t| t.chars().count() < 3) {
        return Vec::new();
    }
    let alike: Vec<Vec<String>> = terms.iter().map(|t| synonyms(t)).collect();
    // The last word may still be being typed.
    let typing = !query.ends_with(' ');
    let mut hits: Vec<(f32, usize)> = Vec::new();
    for (i, s) in index.iter().enumerate() {
        let mut score = 0.0;
        let mut matched = 0;
        for (n, t) in terms.iter().enumerate() {
            let found = if has(&s.words, t) {
                1.0
            } else if alike[n].iter().any(|w| has(&s.words, w)) {
                0.8
            } else if typing && n + 1 == terms.len() && t.len() >= 3 && has_prefix(&s.words, t) {
                0.6
            } else {
                0.0
            };
            if found > 0.0 {
                matched += 1;
                score += found;
                if has(&s.title_words, t) {
                    score += 1.0;
                }
            }
        }
        // Every word should land, but one may miss in a longer question.
        if matched == terms.len() || (terms.len() >= 3 && matched + 1 == terms.len()) {
            hits.push((score * matched as f32 / terms.len() as f32, i));
        }
    }
    hits.sort_by(|a, b| b.0.total_cmp(&a.0));
    hits.into_iter()
        .take(limit)
        .map(|(_, i)| {
            let s = &index[i];
            Hit {
                slug: s.slug,
                anchor: s.anchor.clone(),
                title: match s.anchor {
                    Some(_) => format!("{} ({})", s.title, s.page),
                    None => s.page.to_owned(),
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> &'static [Section] {
        INDEX.get_or_init(build)
    }

    #[test]
    fn words_only_in_a_sections_text_find_it() {
        // "flushes" appears only in the text about saving safely.
        let hits = search_in(index(), "flush", 4);
        assert!(hits.iter().any(|h| h.slug == "projects"), "{hits:?}");
    }

    #[test]
    fn a_word_being_typed_matches_its_start() {
        let hits = search_in(index(), "stabilizat", 4);
        assert!(!hits.is_empty());
        assert!(
            search_in(index(), "stabilizat ", 4).is_empty(),
            "a whole word must match"
        );
    }

    #[test]
    fn nonsense_finds_nothing() {
        assert!(search_in(index(), "qwzx vbnm", 4).is_empty());
        assert!(search_in(index(), "a", 4).is_empty());
    }

    /// Fast enough to run on every keystroke (it runs on the UI thread).
    #[test]
    fn a_search_is_quick() {
        let index = index();
        let start = std::time::Instant::now();
        for q in [
            "onion skin opacity",
            "how do I export a video",
            "stab",
            "brush",
        ] {
            let _ = search_in(index, q, 4);
        }
        let each = start.elapsed() / 4;
        eprintln!("guide search: {} sections, {each:?} a query", index.len());
        // Generous for a debug build on a busy machine; release is far less.
        assert!(each < std::time::Duration::from_millis(20), "{each:?}");
    }
}
