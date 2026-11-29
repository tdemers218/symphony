//! Noise for Distort's Turbulence and Turbulent Noise: gradient (Perlin)
//! and simplex noise in 3D (the third axis is Evolution), layered as
//! Harmony 27.1's pages describe their Noise and Fractal types.

use symphony_core::distort::{FractalType, Noise, NoiseType};

fn hash(seed: u32, x: i32, y: i32, z: i32) -> u32 {
    let mut h = seed
        ^ (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb_352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

/// One of the 12 edge directions of a cube, by hash.
fn gradient(h: u32, x: f32, y: f32, z: f32) -> f32 {
    match h % 12 {
        0 => x + y,
        1 => -x + y,
        2 => x - y,
        3 => -x - y,
        4 => x + z,
        5 => -x + z,
        6 => x - z,
        7 => -x - z,
        8 => y + z,
        9 => -y + z,
        10 => y - z,
        _ => -y - z,
    }
}

/// Gradient noise, about -1 to 1.
pub fn perlin(seed: u32, x: f32, y: f32, z: f32) -> f32 {
    let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
    let (fx, fy, fz) = (x - x0, y - y0, z - z0);
    let (ix, iy, iz) = (x0 as i32, y0 as i32, z0 as i32);
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v, w) = (fade(fx), fade(fy), fade(fz));
    let corner = |dx: i32, dy: i32, dz: i32| {
        gradient(
            hash(seed, ix + dx, iy + dy, iz + dz),
            fx - dx as f32,
            fy - dy as f32,
            fz - dz as f32,
        )
    };
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = l(corner(0, 0, 0), corner(1, 0, 0), u);
    let x10 = l(corner(0, 1, 0), corner(1, 1, 0), u);
    let x01 = l(corner(0, 0, 1), corner(1, 0, 1), u);
    let x11 = l(corner(0, 1, 1), corner(1, 1, 1), u);
    l(l(x00, x10, v), l(x01, x11, v), w)
}

/// Simplex noise (Gustavson's 3D), about -1 to 1: more contrast and less
/// grid-aligned than gradient noise.
pub fn simplex(seed: u32, x: f32, y: f32, z: f32) -> f32 {
    const F3: f32 = 1.0 / 3.0;
    const G3: f32 = 1.0 / 6.0;
    let s = (x + y + z) * F3;
    let (i, j, k) = ((x + s).floor(), (y + s).floor(), (z + s).floor());
    let t = (i + j + k) * G3;
    let (x0, y0, z0) = (x - (i - t), y - (j - t), z - (k - t));
    let (i1, j1, k1, i2, j2, k2) = if x0 >= y0 {
        if y0 >= z0 {
            (1, 0, 0, 1, 1, 0)
        } else if x0 >= z0 {
            (1, 0, 0, 1, 0, 1)
        } else {
            (0, 0, 1, 1, 0, 1)
        }
    } else if y0 < z0 {
        (0, 0, 1, 0, 1, 1)
    } else if x0 < z0 {
        (0, 1, 0, 0, 1, 1)
    } else {
        (0, 1, 0, 1, 1, 0)
    };
    let (i, j, k) = (i as i32, j as i32, k as i32);
    let corners = [
        (0, 0, 0, x0, y0, z0),
        (
            i1,
            j1,
            k1,
            x0 - i1 as f32 + G3,
            y0 - j1 as f32 + G3,
            z0 - k1 as f32 + G3,
        ),
        (
            i2,
            j2,
            k2,
            x0 - i2 as f32 + 2.0 * G3,
            y0 - j2 as f32 + 2.0 * G3,
            z0 - k2 as f32 + 2.0 * G3,
        ),
        (1, 1, 1, x0 - 1.0 + 0.5, y0 - 1.0 + 0.5, z0 - 1.0 + 0.5),
    ];
    let mut n = 0.0;
    for (di, dj, dk, cx, cy, cz) in corners {
        let t = 0.6 - cx * cx - cy * cy - cz * cz;
        if t > 0.0 {
            let t2 = t * t;
            n += t2 * t2 * gradient(hash(seed, i + di, j + dj, k + dk), cx, cy, cz);
        }
    }
    32.0 * n
}

/// One layer of the noise type, about -1 to 1.
fn layer(kind: NoiseType, seed: u32, x: f32, y: f32, z: f32) -> f32 {
    match kind {
        NoiseType::Simplex => simplex(seed, x, y, z),
        NoiseType::Sinusoidal => {
            let tau = std::f32::consts::TAU;
            ((x * tau + z).sin() * (y * tau + z * 0.7).sin()).clamp(-1.0, 1.0)
        }
        NoiseType::SubScaling => {
            // A finer noise added where the first is dark.
            let first = perlin(seed, x, y, z);
            let dark = (-first).max(0.0);
            first + dark * perlin(seed ^ 0x5bd1_e995, x * 2.7, y * 2.7, z * 1.3)
        }
        NoiseType::Perlin | NoiseType::Rocky | NoiseType::SmallBumps => perlin(seed, x, y, z),
    }
}

/// The noise at `(x, y)` (in noise units: frequency already applied), 0 to
/// 1.
pub fn sample(n: &Noise, seed: u32, x: f32, y: f32) -> f32 {
    let layers = n.complexity.clamp(0.0, 7.0);
    let count = layers.floor() as u32 + 1;
    let (mut sum, mut norm) = (0.0, 0.0);
    let (mut amp, mut freq, mut evo) = (1.0, 1.0, 1.0);
    for i in 0..=count.min(8) {
        // The last layer comes in gradually as Complexity rises.
        let weight = if i < count {
            1.0
        } else {
            layers - layers.floor()
        };
        if weight <= 0.0 {
            break;
        }
        let v = layer(
            n.kind,
            seed.wrapping_add(i * 1013),
            x * freq,
            y * freq,
            n.evolution * evo,
        );
        let v = match n.fractal {
            FractalType::TurbulentTwist => v.abs() * 2.0 - 1.0,
            FractalType::Terrain => 1.0 - v.abs() * 2.0,
            _ => v,
        };
        sum += v * amp * weight;
        norm += amp * weight;
        amp *= n.gain.clamp(0.0, 1.0);
        freq *= n.sub_scaling.max(1.0);
        evo *= n.evolution_frequency.max(0.0);
    }
    let mut v = (sum / norm.max(1e-6) * 0.5 + 0.5).clamp(0.0, 1.0);
    v = match n.fractal {
        // Darker greys go to black, for contrast.
        FractalType::Threshold => ((v - 0.45) / 0.55).clamp(0.0, 1.0),
        FractalType::InvertThreshold => 1.0 - ((v - 0.45) / 0.55).clamp(0.0, 1.0),
        FractalType::Terrain => v * v * (3.0 - 2.0 * v),
        _ => v,
    };
    match n.kind {
        // Extremes pulled toward the middle greys.
        NoiseType::Rocky => 0.5 + (v - 0.5) * 0.6,
        // Middle greys become dark lines, extremes whitish.
        NoiseType::SmallBumps => (v * 2.0 - 1.0).abs(),
        _ => v,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_stays_in_range_and_varies() {
        for kind in NoiseType::ALL {
            for fractal in FractalType::ALL {
                let n = Noise {
                    kind,
                    fractal,
                    ..Noise::default()
                };
                let mut lo: f32 = 1.0;
                let mut hi: f32 = 0.0;
                for i in 0..400 {
                    let v = sample(&n, 7, i as f32 * 0.173, i as f32 * 0.091);
                    assert!((0.0..=1.0).contains(&v), "{kind:?} {fractal:?} {v}");
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
                assert!(hi - lo > 0.05, "{kind:?} {fractal:?} is flat");
            }
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_noise() {
        assert_eq!(perlin(3, 1.3, 2.7, 0.5), perlin(3, 1.3, 2.7, 0.5));
        assert_ne!(perlin(3, 1.3, 2.7, 0.5), perlin(4, 1.3, 2.7, 0.5));
    }
}
