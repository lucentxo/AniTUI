use ratatui::style::Color;

/// `bg` is the one surface color for the screen and every panel, so boxes differ only by their borders.
pub struct Theme {
    pub name: &'static str,
    pub bg: Color,
    pub highlight: Color,
    pub text: Color,
    pub primary: Color,
    pub accent: Color,
    pub info: Color,
    pub warn: Color,
    pub success: Color,
    pub muted: Color,
    pub edge: Color,
}

const fn hex(rgb: u32) -> Color {
    Color::Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// The first theme is the default.
pub static THEMES: [Theme; 16] = [
    Theme {
        name: "nyaa",
        bg: hex(0x181626),
        highlight: hex(0x2a2642),
        text: hex(0xf0eef8),
        primary: hex(0xbb9af7),
        accent: hex(0xff89b4),
        info: hex(0x7dcfff),
        warn: hex(0xe0af68),
        success: hex(0x9ece6a),
        muted: hex(0x847fa5),
        edge: hex(0x383252),
    },
    Theme {
        name: "catppuccin",
        bg: hex(0x1e1e2e),
        highlight: hex(0x313244),
        text: hex(0xcdd6f4),
        primary: hex(0xcba6f7),
        accent: hex(0xf5c2e7),
        info: hex(0x89dceb),
        warn: hex(0xf9e2af),
        success: hex(0xa6e3a1),
        muted: hex(0x7f849c),
        edge: hex(0x45475a),
    },
    Theme {
        name: "gruvbox",
        bg: hex(0x282828),
        highlight: hex(0x3c3836),
        text: hex(0xebdbb2),
        primary: hex(0xd3869b),
        accent: hex(0xfe8019),
        info: hex(0x83a598),
        warn: hex(0xfabd2f),
        success: hex(0xb8bb26),
        muted: hex(0xa89984),
        edge: hex(0x504945),
    },
    Theme {
        name: "nord",
        bg: hex(0x2e3440),
        highlight: hex(0x3b4252),
        text: hex(0xeceff4),
        primary: hex(0x81a1c1),
        accent: hex(0xb48ead),
        info: hex(0x88c0d0),
        warn: hex(0xebcb8b),
        success: hex(0xa3be8c),
        muted: hex(0x7b88a1),
        edge: hex(0x4c566a),
    },
    Theme {
        name: "rose-pine",
        bg: hex(0x191724),
        highlight: hex(0x26233a),
        text: hex(0xe0def4),
        primary: hex(0xc4a7e7),
        accent: hex(0xeb6f92),
        info: hex(0x9ccfd8),
        warn: hex(0xf6c177),
        success: hex(0x3e8fb0),
        muted: hex(0x908caa),
        edge: hex(0x403d52),
    },
    Theme {
        name: "latte",
        bg: hex(0xeff1f5),
        highlight: hex(0xccd0da),
        text: hex(0x4c4f69),
        primary: hex(0x8839ef),
        accent: hex(0xd20f39),
        info: hex(0x1e66f5),
        warn: hex(0xa96500),
        success: hex(0x36871f),
        muted: hex(0x6c6f85),
        edge: hex(0xbcc0cc),
    },
    Theme {
        name: "dracula",
        bg: hex(0x282a36),
        highlight: hex(0x44475a),
        text: hex(0xf8f8f2),
        primary: hex(0xbd93f9),
        accent: hex(0xff79c6),
        info: hex(0x8be9fd),
        warn: hex(0xf1fa8c),
        success: hex(0x50fa7b),
        muted: hex(0x8d97bd),
        edge: hex(0x565a75),
    },
    Theme {
        name: "everforest",
        bg: hex(0x2d353b),
        highlight: hex(0x3d484d),
        text: hex(0xd3c6aa),
        primary: hex(0xa7c080),
        accent: hex(0xe69875),
        info: hex(0x7fbbb3),
        warn: hex(0xdbbc7f),
        success: hex(0x83c092),
        muted: hex(0x9da9a0),
        edge: hex(0x4f585e),
    },
    Theme {
        name: "kanagawa",
        bg: hex(0x1f1f28),
        highlight: hex(0x2d4f67),
        text: hex(0xdcd7ba),
        primary: hex(0x7e9cd8),
        accent: hex(0xffa066),
        info: hex(0x7fb4ca),
        warn: hex(0xe6c384),
        success: hex(0x98bb6c),
        muted: hex(0x8a8980),
        edge: hex(0x54546d),
    },
    Theme {
        name: "solarized",
        bg: hex(0x002b36),
        highlight: hex(0x073642),
        text: hex(0xeee8d5),
        primary: hex(0x268bd2),
        accent: hex(0xe8703a),
        info: hex(0x2aa198),
        warn: hex(0xb58900),
        success: hex(0x859900),
        muted: hex(0x839496),
        edge: hex(0x2f5560),
    },
    Theme {
        name: "monokai",
        bg: hex(0x272822),
        highlight: hex(0x3e3d32),
        text: hex(0xf8f8f2),
        primary: hex(0xa6e22e),
        accent: hex(0xff6188),
        info: hex(0x66d9ef),
        warn: hex(0xe6db74),
        success: hex(0xa9dc76),
        muted: hex(0x9b977f),
        edge: hex(0x57584f),
    },
    Theme {
        name: "synthwave",
        bg: hex(0x120b2e),
        highlight: hex(0x2d1b5e),
        text: hex(0xf5e9ff),
        primary: hex(0xff2e97),
        accent: hex(0x00f0ff),
        info: hex(0x9d7bff),
        warn: hex(0xffd319),
        success: hex(0x3dffa2),
        muted: hex(0x8f7fc4),
        edge: hex(0x4b2f8a),
    },
    Theme {
        name: "matrix",
        bg: hex(0x000000),
        highlight: hex(0x0c2b12),
        text: hex(0xc8facc),
        primary: hex(0x00e63d),
        accent: hex(0x9dff57),
        info: hex(0x35c98f),
        warn: hex(0xd4e157),
        success: hex(0x00ff66),
        muted: hex(0x4c9a5c),
        edge: hex(0x1c4a27),
    },
    Theme {
        name: "mono",
        bg: hex(0x0e0e0e),
        highlight: hex(0x2a2a2a),
        text: hex(0xe6e6e6),
        primary: hex(0xffffff),
        accent: hex(0xffffff),
        info: hex(0xc4c4c4),
        warn: hex(0xd8d8d8),
        success: hex(0xb0b0b0),
        muted: hex(0x8a8a8a),
        edge: hex(0x444444),
    },
    Theme {
        name: "sakura",
        bg: hex(0xfff3f6),
        highlight: hex(0xffd9e3),
        text: hex(0x4a2c3a),
        primary: hex(0xb8326e),
        accent: hex(0xc92a4b),
        info: hex(0x7a4fc0),
        warn: hex(0xa65f00),
        success: hex(0x3f7d3a),
        muted: hex(0x8f6577),
        edge: hex(0xf0b3c5),
    },
    Theme {
        name: "paper",
        bg: hex(0xfbf1c7),
        highlight: hex(0xebdbb2),
        text: hex(0x3c3836),
        primary: hex(0x8f3f71),
        accent: hex(0xaf3a03),
        info: hex(0x076678),
        warn: hex(0x9a5f0a),
        success: hex(0x66610b),
        muted: hex(0x7c6f64),
        edge: hex(0xbdae93),
    },
];

pub fn by_name(name: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|theme| theme.name == name)
}

/// The theme after `current`, or the one before it.
pub fn cycle(current: &Theme, back: bool) -> &'static Theme {
    let index = THEMES.iter().position(|theme| theme.name == current.name).unwrap_or(0);
    let step = if back { THEMES.len() - 1 } else { 1 };
    &THEMES[(index + step) % THEMES.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast ratio, from 1 to 21.
    fn contrast(a: Color, b: Color) -> f64 {
        let luminance = |color| {
            let Color::Rgb(r, g, b) = color else { panic!("themes use RGB colors") };
            let [r, g, b] = [r, g, b].map(|channel| {
                let c = f64::from(channel) / 255.0;
                if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_theme_is_readable_and_reachable() {
        let mut low = Vec::new();
        for t in &THEMES {
            for (what, front, back, least) in [
                ("text", t.text, t.bg, 7.0),
                ("text on highlight", t.text, t.highlight, 4.5),
                ("accent on highlight", t.accent, t.highlight, 3.0),
                ("primary", t.primary, t.bg, 3.0),
                ("accent", t.accent, t.bg, 3.0),
                ("info", t.info, t.bg, 3.0),
                ("warn", t.warn, t.bg, 3.0),
                ("success", t.success, t.bg, 3.0),
                ("muted", t.muted, t.bg, 3.0),
            ] {
                let ratio = contrast(front, back);
                if ratio < least {
                    low.push(format!("{} {what}: {ratio:.2} < {least}", t.name));
                }
            }
            assert_eq!(cycle(cycle(t, false), true).name, t.name, "duplicate theme name");
        }
        assert!(low.is_empty(), "{low:#?}");
    }
}
