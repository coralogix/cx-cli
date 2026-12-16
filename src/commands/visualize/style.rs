use super::view::Tone;
use super::ColorChoice;

#[derive(Copy, Clone, PartialEq, Debug)]
pub enum ColorLevel {
    None,
    Ansi256,
    TrueColor,
}

pub fn detect_color(
    choice: ColorChoice,
    stdout_tty: bool,
    no_color: bool,
    colorterm: Option<&str>,
) -> ColorLevel {
    let on = match choice {
        ColorChoice::Never => false,
        ColorChoice::Always => true,
        ColorChoice::Auto => stdout_tty && !no_color,
    };
    match (on, colorterm) {
        (false, _) => ColorLevel::None,
        (true, Some("truecolor" | "24bit")) => ColorLevel::TrueColor,
        (true, _) => ColorLevel::Ansi256,
    }
}

const fn hex(v: u32) -> (u8, u8, u8) {
    ((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

const PALETTE: [u32; 8] = [
    0x6e9fff, 0xb18cff, 0x3ddc97, 0xff9a52, 0x3fc5d6, 0xf5b544, 0xf27d83, 0x9fbcff,
];
const RANK: [u32; 3] = [0xe5484d, 0xf27d83, 0xf7b0b4];
const HEAT: [u32; 5] = [0x22508a, 0x2f86b0, 0x4cc0b5, 0xf1d35c, 0xef5a3c];

pub fn heat(level: usize) -> (u8, u8, u8) {
    hex(HEAT[level.min(HEAT.len() - 1)])
}

pub fn rgb(tone: Tone) -> (u8, u8, u8) {
    hex(match tone {
        Tone::Total => 0x8b95a1,
        Tone::Error => 0xf0525a,
        Tone::Critical => 0xb4232f,
        Tone::Warning => 0xf5b544,
        Tone::Info => 0x3fc5d6,
        Tone::Debug | Tone::Dim => 0x7d8896,
        Tone::Ok => 0x3ddc97,
        Tone::Guard => 0x6e9fff,
        Tone::Series(i) => PALETTE[i as usize % PALETTE.len()],
        Tone::Rank(i) => RANK[(i as usize).min(RANK.len() - 1)],
    })
}

pub fn to_ansi256(r: u8, g: u8, b: u8) -> u8 {
    const LEVELS: [i32; 6] = [0, 95, 135, 175, 215, 255];
    let near = |v: u8| {
        (0..6)
            .min_by_key(|&i| (LEVELS[i] - v as i32).abs())
            .unwrap_or(0)
    };
    let dist = |(x, y, z): (i32, i32, i32)| {
        (x - r as i32).pow(2) + (y - g as i32).pow(2) + (z - b as i32).pow(2)
    };
    let (ri, gi, bi) = (near(r), near(g), near(b));
    let cube = (LEVELS[ri], LEVELS[gi], LEVELS[bi]);
    let avg = (r as i32 + g as i32 + b as i32) / 3;
    let gi_ramp = ((avg - 8 + 5) / 10).clamp(0, 23);
    let grey = 8 + 10 * gi_ramp;
    if dist((grey, grey, grey)) < dist(cube) {
        232 + gi_ramp as u8
    } else {
        (16 + 36 * ri + 6 * gi + bi) as u8
    }
}

pub fn marker(series_index: usize) -> char {
    const MARKERS: [char; 5] = ['*', '+', 'x', 'o', '#'];
    MARKERS[series_index % MARKERS.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_without_tty_is_none() {
        assert_eq!(
            detect_color(ColorChoice::Auto, false, false, Some("truecolor")),
            ColorLevel::None
        );
    }

    #[test]
    fn auto_tty_truecolor() {
        assert_eq!(
            detect_color(ColorChoice::Auto, true, false, Some("truecolor")),
            ColorLevel::TrueColor
        );
        assert_eq!(
            detect_color(ColorChoice::Auto, true, false, Some("24bit")),
            ColorLevel::TrueColor
        );
    }

    #[test]
    fn auto_tty_plain() {
        assert_eq!(
            detect_color(ColorChoice::Auto, true, false, None),
            ColorLevel::Ansi256
        );
    }

    #[test]
    fn no_color_env_wins_for_auto() {
        assert_eq!(
            detect_color(ColorChoice::Auto, true, true, Some("truecolor")),
            ColorLevel::None
        );
    }

    #[test]
    fn always_ignores_tty() {
        assert_eq!(
            detect_color(ColorChoice::Always, false, true, None),
            ColorLevel::Ansi256
        );
        assert_eq!(
            detect_color(ColorChoice::Always, false, true, Some("truecolor")),
            ColorLevel::TrueColor
        );
    }

    #[test]
    fn never_is_none() {
        assert_eq!(
            detect_color(ColorChoice::Never, true, false, Some("truecolor")),
            ColorLevel::None
        );
    }

    #[test]
    fn ansi256_of_pure_red() {
        assert_eq!(to_ansi256(255, 0, 0), 196);
    }

    #[test]
    fn ansi256_prefers_grey_ramp_for_greys() {
        assert_eq!(to_ansi256(0x8b, 0x8b, 0x8b), 245);
    }

    #[test]
    fn tones_rank_clamps_and_series_cycles() {
        assert_eq!(rgb(Tone::Error), (0xf0, 0x52, 0x5a));
        assert_eq!(rgb(Tone::Rank(9)), (0xf7, 0xb0, 0xb4));
        assert_eq!(rgb(Tone::Series(8)), rgb(Tone::Series(0)));
        assert_eq!(marker(5), '*');
    }
}
