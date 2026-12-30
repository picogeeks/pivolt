use ratatui::style::Color;

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
    pub bg: Color,
    pub surface: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    pub primary: Color,
    pub accent: Color,
    pub cyan: Color,
    pub green: Color,
    pub yellow: Color,
    pub peach: Color,
    pub red: Color,
}

pub const BRAND_PINK: Color = Color::Rgb(0xD6, 0x28, 0x57);
pub const BRAND_GREEN: Color = Color::Rgb(0x6C, 0xC0, 0x4A);

pub const THEMES: [Theme; 6] = [
    Theme {
        name: "Tokyo Night",
        bg: Color::Rgb(0x1a, 0x1b, 0x26),
        surface: Color::Rgb(0x24, 0x28, 0x3b),
        border: Color::Rgb(0x41, 0x48, 0x68),
        text: Color::Rgb(0xc0, 0xca, 0xf5),
        muted: Color::Rgb(0x56, 0x5f, 0x89),
        primary: Color::Rgb(0x7a, 0xa2, 0xf7),
        accent: Color::Rgb(0xbb, 0x9a, 0xf7),
        cyan: Color::Rgb(0x7d, 0xcf, 0xff),
        green: Color::Rgb(0x9e, 0xce, 0x6a),
        yellow: Color::Rgb(0xe0, 0xaf, 0x68),
        peach: Color::Rgb(0xff, 0x9e, 0x64),
        red: Color::Rgb(0xf7, 0x76, 0x8e),
    },
    Theme {
        name: "Catppuccin Mocha",
        bg: Color::Rgb(0x1e, 0x1e, 0x2e),
        surface: Color::Rgb(0x31, 0x32, 0x44),
        border: Color::Rgb(0x45, 0x47, 0x5a),
        text: Color::Rgb(0xcd, 0xd6, 0xf4),
        muted: Color::Rgb(0x6c, 0x70, 0x86),
        primary: Color::Rgb(0x89, 0xb4, 0xfa),
        accent: Color::Rgb(0xcb, 0xa6, 0xf7),
        cyan: Color::Rgb(0x94, 0xe2, 0xd5),
        green: Color::Rgb(0xa6, 0xe3, 0xa1),
        yellow: Color::Rgb(0xf9, 0xe2, 0xaf),
        peach: Color::Rgb(0xfa, 0xb3, 0x87),
        red: Color::Rgb(0xf3, 0x8b, 0xa8),
    },
    Theme {
        name: "Raspberry Pi",
        bg: Color::Rgb(0x19, 0x13, 0x18),
        surface: Color::Rgb(0x27, 0x1d, 0x24),
        border: Color::Rgb(0x4d, 0x33, 0x44),
        text: Color::Rgb(0xf5, 0xe9, 0xf0),
        muted: Color::Rgb(0x8f, 0x73, 0x84),
        primary: Color::Rgb(0xd6, 0x28, 0x57),
        accent: Color::Rgb(0xff, 0x6b, 0x95),
        cyan: Color::Rgb(0x56, 0xcf, 0xe1),
        green: Color::Rgb(0x6c, 0xc0, 0x4a),
        yellow: Color::Rgb(0xff, 0xd1, 0x66),
        peach: Color::Rgb(0xf7, 0x8c, 0x6b),
        red: Color::Rgb(0xff, 0x4d, 0x6d),
    },
    Theme {
        name: "Dracula",
        bg: Color::Rgb(0x28, 0x2a, 0x36),
        surface: Color::Rgb(0x34, 0x37, 0x46),
        border: Color::Rgb(0x62, 0x72, 0xa4),
        text: Color::Rgb(0xf8, 0xf8, 0xf2),
        muted: Color::Rgb(0x62, 0x72, 0xa4),
        primary: Color::Rgb(0xbd, 0x93, 0xf9),
        accent: Color::Rgb(0xff, 0x79, 0xc6),
        cyan: Color::Rgb(0x8b, 0xe9, 0xfd),
        green: Color::Rgb(0x50, 0xfa, 0x7b),
        yellow: Color::Rgb(0xf1, 0xfa, 0x8c),
        peach: Color::Rgb(0xff, 0xb8, 0x6c),
        red: Color::Rgb(0xff, 0x55, 0x55),
    },
    Theme {
        name: "Nord",
        bg: Color::Rgb(0x2e, 0x34, 0x40),
        surface: Color::Rgb(0x3b, 0x42, 0x52),
        border: Color::Rgb(0x4c, 0x56, 0x6a),
        text: Color::Rgb(0xec, 0xef, 0xf4),
        muted: Color::Rgb(0x7b, 0x88, 0xa1),
        primary: Color::Rgb(0x88, 0xc0, 0xd0),
        accent: Color::Rgb(0xb4, 0x8e, 0xad),
        cyan: Color::Rgb(0x8f, 0xbc, 0xbb),
        green: Color::Rgb(0xa3, 0xbe, 0x8c),
        yellow: Color::Rgb(0xeb, 0xcb, 0x8b),
        peach: Color::Rgb(0xd0, 0x87, 0x70),
        red: Color::Rgb(0xbf, 0x61, 0x6a),
    },
    Theme {
        name: "Gruvbox Dark",
        bg: Color::Rgb(0x28, 0x28, 0x28),
        surface: Color::Rgb(0x3c, 0x38, 0x36),
        border: Color::Rgb(0x50, 0x49, 0x45),
        text: Color::Rgb(0xeb, 0xdb, 0xb2),
        muted: Color::Rgb(0x92, 0x83, 0x74),
        primary: Color::Rgb(0x83, 0xa5, 0x98),
        accent: Color::Rgb(0xd3, 0x86, 0x9b),
        cyan: Color::Rgb(0x8e, 0xc0, 0x7c),
        green: Color::Rgb(0xb8, 0xbb, 0x26),
        yellow: Color::Rgb(0xfa, 0xbd, 0x2f),
        peach: Color::Rgb(0xfe, 0x80, 0x19),
        red: Color::Rgb(0xfb, 0x49, 0x34),
    },
];

impl Theme {
    pub fn rail_colors(&self) -> [Color; 6] {
        [
            self.cyan,
            self.green,
            self.yellow,
            self.accent,
            self.peach,
            self.primary,
        ]
    }

    pub fn cpu_temp_color(&self, temp_c: f64) -> Color {
        if temp_c >= 75.0 {
            self.red
        } else if temp_c >= 60.0 {
            self.yellow
        } else {
            self.green
        }
    }

    pub fn nvme_temp_color(&self, temp_c: f64) -> Color {
        if temp_c >= 70.0 {
            self.red
        } else if temp_c >= 55.0 {
            self.yellow
        } else {
            self.green
        }
    }

    pub fn ext5v_color(&self, volts: f64) -> Color {
        if volts < 4.80 {
            self.red
        } else if volts < 4.95 {
            self.yellow
        } else {
            self.green
        }
    }

    pub fn power_color(&self, watts: f64, is_pi_scale: bool) -> Color {
        let (warn, high) = if is_pi_scale {
            (5.5, 9.0)
        } else {
            (20.0, 45.0)
        };
        if watts >= high {
            self.red
        } else if watts >= warn {
            self.yellow
        } else {
            self.green
        }
    }

    pub fn governor_color(&self, gov: &str) -> Color {
        match gov {
            "powersave" => self.cyan,
            "performance" => self.peach,
            _ => self.green,
        }
    }
}
