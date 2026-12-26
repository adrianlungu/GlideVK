//! Smaller copies of a texture, for drawing it smaller than it is.

/// How many levels there are, down to a single pixel.
pub fn levels(width: u32, height: u32) -> u32 {
    width.max(height).max(1).ilog2() + 1
}

/// Width and height of a level.
pub fn size(width: u32, height: u32, level: u32) -> (u32, u32) {
    ((width >> level).max(1), (height >> level).max(1))
}

/// Bytes the first `levels` levels take, one after the other.
pub fn bytes(width: u32, height: u32, levels: u32) -> u64 {
    (0..levels)
        .map(|level| {
            let (w, h) = size(width, height, level);
            u64::from(w) * u64::from(h) * 4
        })
        .sum()
}

/// Whether any pixel has a colour, as closely as the shader compares it with a
/// chroma key.
pub fn has_colour(rgba: &[u8], colour: [f32; 3]) -> bool {
    let colour = colour.map(|channel| (channel * 255.0).round() as u8);
    rgba.as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel.iter().zip(colour).all(|(a, b)| a.abs_diff(b) <= 1))
}

/// The mean of four pixels. Transparent ones do not lend their colour, which
/// is often black, to the visible ones.
fn mean(pixels: [[u8; 4]; 4]) -> [u8; 4] {
    let sum = |channel: usize| pixels.iter().map(|p| u32::from(p[channel])).sum::<u32>();
    let alpha = sum(3);
    if alpha == 0 || alpha == 4 * 255 {
        return core::array::from_fn(|channel| ((sum(channel) + 2) / 4) as u8);
    }
    core::array::from_fn(|channel| match channel {
        3 => ((alpha + 2) / 4) as u8,
        _ => {
            let weighted: u32 = pixels
                .iter()
                .map(|p| u32::from(p[channel]) * u32::from(p[3]))
                .sum();
            ((weighted + alpha / 2) / alpha) as u8
        }
    })
}

/// `rgba` followed by all its smaller levels.
pub fn make(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let count = levels(width, height);
    let mut all = Vec::with_capacity(bytes(width, height, count) as usize);
    all.extend_from_slice(rgba);
    all.resize(bytes(width, height, 1) as usize, 0);
    let mut from = 0;
    for level in 1..count {
        let (above_w, above_h) = size(width, height, level - 1);
        let (w, h) = size(width, height, level);
        let start = all.len();
        for y in 0..h {
            // A side that is already one pixel long is not halved.
            let rows = [2 * y, 2 * y + 1].map(|y| y.min(above_h - 1) * above_w);
            for x in 0..w {
                let columns = [2 * x, 2 * x + 1].map(|x| x.min(above_w - 1));
                let pixel = |row: u32, column: u32| {
                    let at = from + (row + column) as usize * 4;
                    [all[at], all[at + 1], all[at + 2], all[at + 3]]
                };
                let small = mean([
                    pixel(rows[0], columns[0]),
                    pixel(rows[0], columns[1]),
                    pixel(rows[1], columns[0]),
                    pixel(rows[1], columns[1]),
                ]);
                all.extend_from_slice(&small);
            }
        }
        from = start;
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_reach_a_single_pixel() {
        assert_eq!(levels(256, 256), 9);
        assert_eq!(levels(8, 1), 4);
        assert_eq!(levels(1, 1), 1);
        assert_eq!(size(8, 2, 3), (1, 1));
        assert_eq!(bytes(4, 2, 3), (8 + 2 + 1) * 4);
        assert_eq!(make(4, 2, &[7; 32]), [7; 44]);
    }

    #[test]
    fn a_level_is_the_mean_of_the_one_above() {
        let (black, white) = ([0, 0, 0, 255], [255; 4]);
        let all = make(2, 2, &[black, white, white, black].concat());
        assert_eq!(all[16..], [128, 128, 128, 255]);
        let all = make(2, 1, &[black, white].concat());
        assert_eq!(all[8..], [128, 128, 128, 255]);
    }

    #[test]
    fn finds_a_chroma_key() {
        let pixels = [90, 80, 70, 255, 1, 0, 255, 255];
        assert!(has_colour(&pixels, [0.0, 0.0, 1.0]));
        assert!(!has_colour(&pixels, [0.0; 3]));
    }

    #[test]
    fn transparent_pixels_leave_no_fringe() {
        let (nothing, red) = ([0; 4], [200, 0, 0, 255]);
        let all = make(2, 2, &[nothing, red, nothing, nothing].concat());
        assert_eq!(all[16..], [200, 0, 0, 64]);
    }
}
