//! Colours that go with a colour: the classic colour-wheel harmonies, and
//! the shadow and highlight an animator would paint it with. All of it is
//! fixed colour maths in OKLCH (no learning, nothing random), so the same
//! colour always suggests the same palette.
//!
//! Turning the hue in OKLCH keeps a colour's lightness, so a harmony's
//! colours sit at the same value as the one they came from; when a hue
//! can't be that vivid at that lightness, its chroma is lowered to the
//! most the screen can show, never its lightness or hue.

use crate::colour::Oklch;

/// Below this chroma a colour reads as grey and has no hue to turn.
const GREY: f32 = 0.025;

/// A set of colours that go with the one it was made from.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub name: &'static str,
    pub tip: &'static str,
    pub colours: Vec<[u8; 3]>,
}

fn turned(base: Oklch, degrees: f32) -> [u8; 3] {
    Oklch {
        h: (base.h + degrees).rem_euclid(360.0),
        ..base
    }
    .to_srgb()
}

/// Move hue `h` towards `target` by at most `most` degrees, the short way
/// round.
fn towards(h: f32, target: f32, most: f32) -> f32 {
    let d = (target - h + 540.0).rem_euclid(360.0) - 180.0;
    (h + d.clamp(-most, most)).rem_euclid(360.0)
}

/// Hues shadows lean to (blue-violet) and highlights lean to (yellow), in
/// OKLCH degrees.
const COOL: f32 = 265.0;
const WARM: f32 = 95.0;

/// The colour's shadow and highlight, painted the way animators often do:
/// the shadow darker and a little cooler, the highlight lighter and a
/// little warmer, rather than the same hue mixed with black or white.
pub fn shading(rgb: [u8; 3]) -> [[u8; 3]; 2] {
    let base = Oklch::from_srgb(rgb);
    let grey = base.c < GREY;
    let shadow = Oklch {
        l: (base.l - 0.16).max(0.05),
        c: base.c * 1.05,
        h: if grey {
            base.h
        } else {
            towards(base.h, COOL, 18.0)
        },
    };
    let highlight = Oklch {
        l: (base.l + 0.13).min(0.98),
        c: base.c * 0.85,
        h: if grey {
            base.h
        } else {
            towards(base.h, WARM, 12.0)
        },
    };
    [shadow.to_srgb(), highlight.to_srgb()]
}

/// Everything suggested for `rgb`. A grey has no hue to turn, so it gets
/// only its shading and its value steps.
pub fn suggestions(rgb: [u8; 3]) -> Vec<Suggestion> {
    let base = Oklch::from_srgb(rgb);
    let mut out = Vec::new();
    let [shadow, highlight] = shading(rgb);
    out.push(Suggestion {
        name: "Shadow and highlight",
        tip: "Darker and a little cooler, lighter and a little warmer: the usual shading \
              for a character's colour",
        colours: vec![shadow, rgb, highlight],
    });
    // Five values of the same hue and chroma, as far as each can hold it.
    out.push(Suggestion {
        name: "Values",
        tip: "The same hue, from dark to light",
        colours: [0.25, 0.4, 0.55, 0.7, 0.85]
            .iter()
            .map(|&l| Oklch { l, ..base }.to_srgb())
            .collect(),
    });
    if base.c < GREY {
        return out;
    }
    for (name, tip, turns) in [
        (
            "Complementary",
            "The opposite hue: the strongest contrast",
            &[180.0][..],
        ),
        (
            "Analogous",
            "The neighbouring hues: calm and close",
            &[-30.0, 30.0][..],
        ),
        (
            "Split complementary",
            "The two hues beside the opposite one: contrast that's easier to balance",
            &[150.0, 210.0][..],
        ),
        (
            "Triadic",
            "Three hues evenly around the wheel",
            &[120.0, 240.0][..],
        ),
        (
            "Square",
            "Four hues evenly around the wheel",
            &[90.0, 180.0, 270.0][..],
        ),
    ] {
        let mut colours = vec![rgb];
        colours.extend(turns.iter().map(|&t| turned(base, t)));
        out.push(Suggestion { name, tip, colours });
    }
    // Quiet versions, for backgrounds behind a character in this colour.
    out.push(Suggestion {
        name: "Muted",
        tip: "The same hue with little colour: backgrounds that let it stand out",
        colours: [0.3, 0.55, 0.8]
            .iter()
            .map(|&l| {
                Oklch {
                    l,
                    c: base.c.min(0.04),
                    h: base.h,
                }
                .to_srgb()
            })
            .collect(),
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hue(rgb: [u8; 3]) -> f32 {
        Oklch::from_srgb(rgb).h
    }

    fn apart(a: f32, b: f32) -> f32 {
        ((a - b + 540.0).rem_euclid(360.0) - 180.0).abs()
    }

    #[test]
    fn complementary_is_the_opposite_hue_at_the_same_lightness() {
        let red = [200, 60, 50];
        let all = suggestions(red);
        let comp = all.iter().find(|s| s.name == "Complementary").unwrap();
        let other = comp.colours[1];
        assert!(apart(hue(other), hue(red)) > 170.0);
        let (a, b) = (Oklch::from_srgb(red).l, Oklch::from_srgb(other).l);
        assert!((a - b).abs() < 0.01, "{a} vs {b}");
    }

    #[test]
    fn every_suggestion_starts_or_includes_the_colour_and_is_unchanging() {
        let c = [60, 120, 200];
        let first = suggestions(c);
        assert_eq!(first, suggestions(c));
        for s in &first {
            if s.name != "Values" && s.name != "Muted" {
                assert!(s.colours.contains(&c), "{}", s.name);
            }
        }
    }

    #[test]
    fn shadows_are_darker_and_cooler_highlights_lighter_and_warmer() {
        let skin = [230, 180, 140];
        let [shadow, highlight] = shading(skin);
        let (s, b, h) = (
            Oklch::from_srgb(shadow),
            Oklch::from_srgb(skin),
            Oklch::from_srgb(highlight),
        );
        assert!(s.l < b.l && h.l > b.l);
        assert!(apart(s.h, COOL) < apart(b.h, COOL));
        assert!(apart(h.h, WARM) < apart(b.h, WARM));
    }

    #[test]
    fn a_grey_gets_no_hue_harmonies() {
        let names: Vec<_> = suggestions([128, 128, 128])
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, ["Shadow and highlight", "Values"]);
    }
}
