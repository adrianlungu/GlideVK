//! Magnifies small bitmap text so that its edges stay clean when it is drawn
//! larger than it was made for.

/// Pixels per texel, along each axis.
pub const FACTOR: u32 = 4;
/// How much steeper edges get. More would fill the gaps in small letters.
const STEEPER: f32 = 2.0;
/// The brightness, of 1, at which a letter's outline runs. A little over half
/// keeps the holes in letters open.
const OUTLINE: f32 = 0.56;

/// Catmull-Rom weights of four neighbouring texels at `t` between the middle
/// two.
fn weights(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        (-t3 + 2.0 * t2 - t) / 2.0,
        (3.0 * t3 - 5.0 * t2 + 2.0) / 2.0,
        (-3.0 * t3 + 4.0 * t2 + t) / 2.0,
        (t3 - t2) / 2.0,
    ]
}

/// How far a colour may be from the line between the background and the
/// letters. Bitmaps with 16-bit colour are a little off it.
const TOLERANCE: f32 = 64.0;

/// The least of each channel in white letters.
const WHITE: f32 = 230.0;

type Colour = [f32; 4];

fn dot(a: Colour, b: Colour) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn minus(a: Colour, b: Colour) -> Colour {
    core::array::from_fn(|i| a[i] - b[i])
}

/// How much of a letter covers each texel, with the colours of the background
/// and the letters. `None` if there are more colours than those two and the
/// steps between them.
fn coverage(texels: &[Colour]) -> Option<(Vec<f32>, Colour, Colour)> {
    let count = |colour: &Colour| texels.iter().filter(|other| *other == colour).count();
    let mut colours: Vec<Colour> = Vec::new();
    for texel in texels {
        if !colours.contains(texel) {
            colours.push(*texel);
            if colours.len() > 64 {
                return None;
            }
        }
    }
    let back = *colours.iter().max_by_key(|colour| count(colour))?;
    let distance = |colour: &Colour| dot(minus(*colour, back), minus(*colour, back));
    let letter = *colours
        .iter()
        .max_by(|a, b| distance(a).total_cmp(&distance(b)))?;
    if letter.iter().any(|&channel| channel < WHITE) {
        return None;
    }
    let line = minus(letter, back);
    let length = dot(line, line);
    if length == 0.0 {
        return None;
    }
    let along = |colour: Colour| dot(minus(colour, back), line) / length;
    let on_line = colours.iter().all(|&colour| {
        let at = along(colour);
        let off: Colour = core::array::from_fn(|i| colour[i] - back[i] - line[i] * at);
        dot(off, off) <= TOLERANCE * TOLERANCE
    });
    on_line.then(|| (texels.iter().map(|&t| along(t)).collect(), back, letter))
}

/// `rgba` enlarged by `FACTOR`, if it holds white letters on one other colour.
/// Games colour those as they draw them. Text that comes in its own colours is
/// often drawn with more than two, and not on every sheet of a font.
/// The steps between the two that soften a bitmap's edges become clean
/// outlines. The background keeps its exact colour, which may be a chroma key.
pub fn text(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let (w, h) = (width as i32, height as i32);
    let (pixels, _) = rgba.as_chunks::<4>();
    let texels: Vec<Colour> = pixels.iter().map(|p| p.map(f32::from)).collect();
    let (covered, back, letter) = coverage(&texels)?;
    let texel = |x: i32, y: i32| covered[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
    let place = |i: i32| {
        let at = (i as f32 + 0.5) / FACTOR as f32 - 0.5;
        (at.floor() as i32, weights(at - at.floor()))
    };
    let size = FACTOR as i32;
    let mut out = Vec::with_capacity(rgba.len() * (FACTOR * FACTOR) as usize);
    for j in 0..h * size {
        let (y, wy) = place(j);
        for i in 0..w * size {
            let (x, wx) = place(i);
            let mut value = 0.0;
            for (dy, wy) in (-1..).zip(wy) {
                for (dx, wx) in (-1..).zip(wx) {
                    value += texel(x + dx, y + dy) * wx * wy;
                }
            }
            let value = ((value - OUTLINE) * STEEPER + 0.5).clamp(0.0, 1.0);
            out.extend(
                back.iter()
                    .zip(letter)
                    .map(|(b, l)| (b + (l - b) * value).round() as u8),
            );
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GREY: [u8; 4] = [66, 65, 66, 255];
    const WHITE_TEXEL: [u8; 4] = [255; 4];

    #[test]
    fn an_edge_is_steep_and_in_its_place() {
        let out = text(
            4,
            2,
            &[GREY, GREY, WHITE_TEXEL, WHITE_TEXEL, GREY, GREY, GREY, GREY].concat(),
        )
        .unwrap();
        let row = &out.as_chunks::<4>().0[..16];
        assert!(row[..7].iter().all(|&p| p == GREY), "{row:?}");
        assert!(row[10..].iter().all(|&p| p == WHITE_TEXEL), "{row:?}");
    }

    #[test]
    fn soft_edges_are_letters_too() {
        let half = [160, 160, 160, 255];
        assert!(text(4, 1, &[GREY, GREY, half, WHITE_TEXEL].concat()).is_some());
        // The darkest step in Metal Fatigue's menu font is a little blue.
        let (black, white, navy) = ([0, 0, 0, 255], [255; 4], [0, 0, 49, 255]);
        assert!(text(4, 1, &[black, black, navy, white].concat()).is_some());
    }

    #[test]
    fn pictures_are_left_alone() {
        let red = [255, 0, 0, 255];
        assert!(text(4, 1, &[GREY, GREY, red, WHITE_TEXEL].concat()).is_none());
        assert!(text(2, 1, &[GREY, GREY].concat()).is_none());
        let cyan = [0, 255, 255, 255];
        assert!(text(4, 1, &[GREY, GREY, GREY, cyan].concat()).is_none());
    }
}
