//! `symphony code …`: check and try a code node from the command line,
//! without opening the app. Made for coding agents (Claude Code, Codex…)
//! working on a node in a folder for an artist: they can run the code,
//! read its mistakes and look at what it makes, then fix it themselves.
//!
//! - `symphony code check FILE`
//! - `symphony code render FILE IN.png OUT.png [--frame N] [--set name=value …] [--input2 IMG] [--input3 IMG] [--input4 IMG]`
//! - `symphony code guide`

use std::ffi::OsString;
use std::path::Path;

const USAGE: &str = "Usage:
  symphony code check FILE
  symphony code render FILE IN.png OUT.png [--frame N] [--set name=value ...] [--input2 IMG] [--input3 IMG] [--input4 IMG]
  symphony code guide";

/// Run `symphony code …` with the arguments after `code`. Returns the
/// exit code: 0 when the code runs (and the render was saved).
pub fn run(args: &[OsString]) -> i32 {
    let args: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    match args.first().map(String::as_str) {
        Some("check") if args.len() == 2 => check(&args[1]),
        Some("render") if args.len() >= 4 => match render(&args[1..]) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("{e}");
                1
            }
        },
        Some("guide") => {
            print!("{}", symphony_code::guide::guide());
            0
        }
        _ => {
            eprintln!("{USAGE}");
            2
        }
    }
}

/// `file:line:column: message`, the form editors and agents read.
fn report(file: &str, e: &symphony_code::Error) -> String {
    format!("{file}:{}:{}: {}", e.line, e.column, e.message)
}

fn check(file: &str) -> i32 {
    let source = match std::fs::read_to_string(file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{file}: {e}");
            return 1;
        }
    };
    match symphony_code::compile_as(&source, None) {
        Ok(p) => {
            println!(
                "{}",
                if p.is_motion() {
                    "Runs, as a motion on a peg."
                } else {
                    "Runs."
                }
            );
            let settings: Vec<_> = p.settings().collect();
            if settings.is_empty() {
                println!("No settings.");
            }
            for u in settings {
                let range = u
                    .range
                    .map(|(a, b)| format!(", {a} to {b}"))
                    .unwrap_or_default();
                println!(
                    "Setting {} ({}{range}), default {:?}",
                    u.label.as_deref().unwrap_or(&u.name),
                    u.ty.name(),
                    &u.default[..match u.ty {
                        symphony_code::Ty::Vec2 => 2,
                        symphony_code::Ty::Vec3 => 3,
                        symphony_code::Ty::Vec4 => 4,
                        _ => 1,
                    }]
                );
            }
            if p.is_motion() {
                // How it moves, so it can be checked without the app.
                let values = p.uniform_values(&|_| None);
                for frame in [1, 6, 12, 18, 24, 48] {
                    let m = p.run_motion(&values, frame as f32, 24.0);
                    println!(
                        "Frame {frame}: position ({:.1}, {:.1}), angle {:.1}, scale ({:.2}, {:.2}), depth {:.1}",
                        m.position[0], m.position[1], m.angle, m.scale[0], m.scale[1], m.depth
                    );
                }
            }
            0
        }
        Err(e) => {
            println!("{}", report(file, &e));
            1
        }
    }
}

fn view(p: &Option<(Vec<u8>, u32, u32)>) -> Option<symphony_code::Image<'_>> {
    p.as_ref().map(|(d, w, h)| symphony_code::Image {
        data: d,
        width: *w,
        height: *h,
    })
}

/// A picture as premultiplied RGBA, as the code reads it.
fn load(path: &str) -> Result<(Vec<u8>, u32, u32), String> {
    let img = image::open(Path::new(path))
        .map_err(|e| format!("{path}: {e}"))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let mut data = img.into_raw();
    for px in data.as_chunks_mut::<4>().0 {
        let a = u16::from(px[3]);
        for c in &mut px[..3] {
            *c = ((u16::from(*c) * a + 127) / 255) as u8;
        }
    }
    Ok((data, w, h))
}

fn render(args: &[String]) -> Result<(), String> {
    let (file, input, output) = (&args[0], &args[1], &args[2]);
    let source = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let program = symphony_code::compile_as(&source, None).map_err(|e| report(file, &e))?;
    if program.is_motion() {
        return Err(format!(
            "{file} is a motion on a peg, not a code node: `symphony code check {file}` shows how it moves."
        ));
    }
    let mut frame = 1.0f32;
    let mut set: Vec<(String, [f32; 4])> = Vec::new();
    let mut more: [Option<String>; 3] = Default::default();
    let mut rest = args[3..].iter();
    while let Some(flag) = rest.next() {
        let mut value = || {
            rest.next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value.\n{USAGE}"))
        };
        match flag.as_str() {
            "--frame" => {
                frame = value()?
                    .parse()
                    .map_err(|_| "--frame takes a number.".to_owned())?
            }
            "--set" => {
                let v = value()?;
                let (name, numbers) = v
                    .split_once('=')
                    .ok_or_else(|| format!("--set takes name=value, not {v}."))?;
                let mut out = [0.0f32; 4];
                for (slot, n) in out.iter_mut().zip(numbers.split(',')) {
                    *slot = n
                        .trim()
                        .parse()
                        .map_err(|_| format!("{n} in --set {v} isn't a number."))?;
                }
                if !program.settings().any(|u| u.name == name) {
                    return Err(format!("The code has no setting called {name}."));
                }
                set.push((name.to_owned(), out));
            }
            "--input2" => more[0] = Some(value()?),
            "--input3" => more[1] = Some(value()?),
            "--input4" => more[2] = Some(value()?),
            other => return Err(format!("Unknown option {other}.\n{USAGE}")),
        }
    }
    let (data, w, h) = load(input)?;
    let extra: Vec<Option<(Vec<u8>, u32, u32)>> = more
        .iter()
        .map(|m| m.as_deref().map(load).transpose())
        .collect::<Result<_, _>>()?;
    let inputs = symphony_code::Inputs {
        image: symphony_code::Image {
            data: &data,
            width: w,
            height: h,
        },
        more: [view(&extra[0]), view(&extra[1]), view(&extra[2])],
        frame,
        fps: 24.0,
        scale: 1.0,
    };
    let values =
        program.uniform_values(&|name| set.iter().find(|(n, _)| n == name).map(|(_, v)| *v));
    let mut out = vec![0u8; data.len()];
    program.run(&inputs, &values, &mut out);
    // Back to straight colour for the PNG.
    for px in out.as_chunks_mut::<4>().0 {
        let a = u16::from(px[3]);
        for c in &mut px[..3] {
            if let Some(v) = (u16::from(*c) * 255 + a / 2).checked_div(a) {
                *c = v.min(255) as u8;
            }
        }
    }
    image::RgbaImage::from_raw(w, h, out)
        .ok_or("The picture's size didn't add up.")?
        .save(output)
        .map_err(|e| format!("{output}: {e}"))?;
    println!("Saved {output}.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    /// An agent's loop: check finds the mistake, then the fixed code
    /// renders with a setting.
    #[test]
    fn check_and_render_from_the_command_line() {
        let dir = std::env::temp_dir().join(format!("symphony-code-cli-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("node.glsl");
        let p = |name: &str| dir.join(name).to_string_lossy().into_owned();
        std::fs::write(&file, "vec4 pixel(vec2 uv) { return smaple(uv); }").unwrap();
        assert_eq!(run(&args(&["check", &p("node.glsl")])), 1);
        std::fs::write(
            &file,
            "uniform float amount = 1.0; // 0..1\nvec4 pixel(vec2 uv) { vec4 c = sample(uv); c.rgb = mix(c.rgb, 1.0 - c.rgb, amount); return c; }",
        )
        .unwrap();
        assert_eq!(run(&args(&["check", &p("node.glsl")])), 0);
        image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 40, 10, 255]))
            .save(dir.join("in.png"))
            .unwrap();
        let code = run(&args(&[
            "render",
            &p("node.glsl"),
            &p("in.png"),
            &p("out.png"),
            "--set",
            "amount=1",
        ]));
        assert_eq!(code, 0);
        let out = image::open(dir.join("out.png")).unwrap().to_rgba8();
        assert_eq!(out.get_pixel(1, 1).0, [55, 215, 245, 255]);
        assert_eq!(
            run(&args(&[
                "render",
                &p("node.glsl"),
                &p("in.png"),
                &p("o.png"),
                "--set",
                "nope=1"
            ])),
            1
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
