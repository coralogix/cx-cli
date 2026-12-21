use super::style::{rgb, to_ansi256, ColorLevel};
use super::view::Tone;

#[derive(Copy, Clone, PartialEq, Debug)]
pub enum LinkMode {
    Osc8,
    Plain,
}

pub fn detect_link_mode(stdout_tty: bool, plain_env: bool) -> LinkMode {
    if stdout_tty && !plain_env {
        LinkMode::Osc8
    } else {
        LinkMode::Plain
    }
}

/// Coralogix green (Tone::Ok, `#3ddc97`) for the link; empty without colour.
fn green(color: ColorLevel) -> String {
    let (r, g, b) = rgb(Tone::Ok);
    match color {
        ColorLevel::None => String::new(),
        ColorLevel::Ansi256 => format!("\x1b[38;5;{}m", to_ansi256(r, g, b)),
        ColorLevel::TrueColor => format!("\x1b[38;2;{r};{g};{b}m"),
    }
}

pub fn format_link(url: &str, mode: LinkMode, color: ColorLevel) -> Vec<String> {
    let (on, off) = match green(color) {
        g if g.is_empty() => (g, ""),
        g => (g, "\x1b[0m"),
    };
    if mode == LinkMode::Plain {
        return vec![format!("{on}{url}{off}")];
    }
    let hint = if color == ColorLevel::None {
        "use --open to open it in the browser".to_string()
    } else {
        "\x1b[2muse --open to open it in the browser\x1b[0m".to_string()
    };
    vec![format!(
        "\x1b]8;;{url}\x1b\\{on}Open in Coralogix \u{2197}{off}\x1b]8;;\x1b\\   {hint}"
    )]
}

pub fn open_urls(urls: &[String]) -> anyhow::Result<()> {
    let errors: Vec<String> = urls
        .iter()
        .filter_map(|url| open::that(url).err().map(|e| format!("{url}: {e}")))
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        anyhow::bail!("could not open the browser: {}", errors.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_when_not_tty() {
        assert_eq!(detect_link_mode(false, false), LinkMode::Plain);
    }

    #[test]
    fn plain_when_env_set() {
        assert_eq!(detect_link_mode(true, true), LinkMode::Plain);
        assert_eq!(detect_link_mode(true, false), LinkMode::Osc8);
    }

    #[test]
    fn osc8_contains_url_and_label() {
        let l = format_link("https://u/x", LinkMode::Osc8, ColorLevel::None);
        assert_eq!(l.len(), 1);
        assert!(l[0].contains("\x1b]8;;https://u/x\x1b\\Open in Coralogix"));
        assert!(l[0].contains("use --open to open it in the browser"));
        assert!(!l[0].contains("\x1b["));
        let c = format_link("https://u/x", LinkMode::Osc8, ColorLevel::TrueColor);
        assert!(c[0].contains("\x1b[38;2;61;220;151mOpen in Coralogix \u{2197}\x1b[0m"));
        assert!(c[0].contains("\x1b[2m"));
        let a = format_link("https://u/x", LinkMode::Osc8, ColorLevel::Ansi256);
        assert!(
            a[0].contains("\x1b[38;5;78mOpen in Coralogix"),
            "{:?}",
            a[0]
        );
    }

    #[test]
    fn plain_is_full_url() {
        assert_eq!(
            format_link("https://u/x", LinkMode::Plain, ColorLevel::None),
            vec!["https://u/x".to_string()]
        );
    }

    #[test]
    fn plain_link_is_green_with_colour() {
        assert_eq!(
            format_link("https://u/x", LinkMode::Plain, ColorLevel::TrueColor),
            vec!["\x1b[38;2;61;220;151mhttps://u/x\x1b[0m".to_string()]
        );
    }
}
