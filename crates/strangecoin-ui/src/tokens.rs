//! Design tokens — generated data lives in `tokens_generated.rs`.
//!
//! `assets/design/tokens.toml` is the single source of truth for both this
//! egui palette and the web CSS variables (ADR-0031 + ADR-0036). Types and
//! accessors stay here; every numeric/color value comes from generated data.

use crate::tokens_generated as generated;

/// Color palette with 7 hues × 11 shades
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorPalette {
    pub primary: [Color; 11],
    pub secondary: [Color; 11],
    pub accent: [Color; 11],
    pub success: [Color; 11],
    pub warning: [Color; 11],
    pub error: [Color; 11],
    pub neutral: [Color; 11],
}

impl Default for ColorPalette {
    fn default() -> Self {
        Self::new()
    }
}

fn palette(hue: &str) -> [Color; 11] {
    let (_, shades) = generated::PALETTE
        .iter()
        .find(|(name, _)| *name == hue)
        .unwrap_or_else(|| panic!("missing generated palette hue {hue}"));
    let mut result = [Color::new(0, 0, 0); 11];
    for (slot, hex) in result.iter_mut().zip(shades.iter()) {
        *slot = Color::from_hex(hex);
    }
    result
}

impl ColorPalette {
    pub fn new() -> Self {
        Self {
            primary: palette("primary"),
            secondary: palette("secondary"),
            accent: palette("accent"),
            success: palette("success"),
            warning: palette("warning"),
            error: palette("error"),
            neutral: palette("neutral"),
        }
    }

    pub fn primary(&self, shade: Shade) -> Color {
        self.primary[shade as usize]
    }

    pub fn secondary(&self, shade: Shade) -> Color {
        self.secondary[shade as usize]
    }

    pub fn accent(&self, shade: Shade) -> Color {
        self.accent[shade as usize]
    }

    pub fn success(&self, shade: Shade) -> Color {
        self.success[shade as usize]
    }

    pub fn warning(&self, shade: Shade) -> Color {
        self.warning[shade as usize]
    }

    pub fn error(&self, shade: Shade) -> Color {
        self.error[shade as usize]
    }

    pub fn neutral(&self, shade: Shade) -> Color {
        self.neutral[shade as usize]
    }
}

/// RGB color representation
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Parse a `#rrggbb` token value (generated data uses this canonical form).
    pub fn from_hex(hex: &str) -> Self {
        let hex = hex.trim_start_matches('#');
        assert_eq!(hex.len(), 6, "color token must be #rrggbb: {hex}");
        Self {
            r: u8::from_str_radix(&hex[0..2], 16).expect("valid red byte"),
            g: u8::from_str_radix(&hex[2..4], 16).expect("valid green byte"),
            b: u8::from_str_radix(&hex[4..6], 16).expect("valid blue byte"),
        }
    }

    pub fn as_egui(&self) -> egui::Color32 {
        egui::Color32::from_rgb(self.r, self.g, self.b)
    }

    pub fn as_css_hex(&self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Calculate contrast ratio against another color
    pub fn contrast_ratio(&self, other: &Color) -> f32 {
        let luminance1 = self.relative_luminance();
        let luminance2 = other.relative_luminance();

        let (lighter, darker) = if luminance1 > luminance2 {
            (luminance1, luminance2)
        } else {
            (luminance2, luminance1)
        };

        (lighter + 0.05) / (darker + 0.05)
    }

    fn relative_luminance(&self) -> f32 {
        let rsrgb = self.r as f32 / 255.0;
        let gsrgb = self.g as f32 / 255.0;
        let bsrgb = self.b as f32 / 255.0;

        let r = if rsrgb <= 0.03928 {
            rsrgb / 12.92
        } else {
            ((rsrgb + 0.055) / 1.055).powf(2.4)
        };
        let g = if gsrgb <= 0.03928 {
            gsrgb / 12.92
        } else {
            ((gsrgb + 0.055) / 1.055).powf(2.4)
        };
        let b = if bsrgb <= 0.03928 {
            bsrgb / 12.92
        } else {
            ((bsrgb + 0.055) / 1.055).powf(2.4)
        };

        0.2126 * r + 0.7152 * g + 0.0722 * b
    }
}

/// Color shade levels (50-950)
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shade {
    _50 = 0,
    _100 = 1,
    _200 = 2,
    _300 = 3,
    _400 = 4,
    _500 = 5,
    _600 = 6,
    _700 = 7,
    _800 = 8,
    _900 = 9,
    _950 = 10,
}

/// Spacing scale with 8 levels
#[derive(Debug, Clone, Copy)]
pub struct SpacingScale {
    pub xs: f32,
    pub sm: f32,
    pub md: f32,
    pub base: f32,
    pub lg: f32,
    pub xl: f32,
    pub _2xl: f32,
    pub _3xl: f32,
}

impl Default for SpacingScale {
    fn default() -> Self {
        Self::new()
    }
}

fn generated_number(table: &[(&str, f32)], name: &str) -> f32 {
    table
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| *value)
        .unwrap_or_else(|| panic!("missing generated token {name}"))
}

impl SpacingScale {
    pub fn new() -> Self {
        Self {
            xs: generated_number(&generated::SPACING, "xs"),
            sm: generated_number(&generated::SPACING, "sm"),
            md: generated_number(&generated::SPACING, "md"),
            base: generated_number(&generated::SPACING, "base"),
            lg: generated_number(&generated::SPACING, "lg"),
            xl: generated_number(&generated::SPACING, "xl"),
            _2xl: generated_number(&generated::SPACING, "2xl"),
            _3xl: generated_number(&generated::SPACING, "3xl"),
        }
    }
}

/// Typography scale with 8 styles (including mono)
#[derive(Debug, Clone)]
pub struct TypographyScale {
    pub xs: TextStyle,
    pub sm: TextStyle,
    pub base: TextStyle,
    pub lg: TextStyle,
    pub xl: TextStyle,
    pub _2xl: TextStyle,
    pub display: TextStyle,
    pub mono: TextStyle,
}

impl Default for TypographyScale {
    fn default() -> Self {
        Self::new()
    }
}

fn text_style(name: &str) -> TextStyle {
    let (_, size, weight, line_height, font_family) = generated::TYPOGRAPHY
        .iter()
        .find(|(key, _, _, _, _)| *key == name)
        .unwrap_or_else(|| panic!("missing generated typography style {name}"));
    TextStyle {
        size: *size,
        weight: *weight,
        line_height: *line_height,
        font_family: (*font_family).to_string(),
    }
}

impl TypographyScale {
    pub fn new() -> Self {
        Self {
            xs: text_style("xs"),
            sm: text_style("sm"),
            base: text_style("base"),
            lg: text_style("lg"),
            xl: text_style("xl"),
            _2xl: text_style("2xl"),
            display: text_style("display"),
            mono: text_style("mono"),
        }
    }
}

/// Text style definition
#[derive(Debug, Clone)]
pub struct TextStyle {
    pub size: f32,
    pub weight: u32,
    pub line_height: f32,
    pub font_family: String,
}

/// Logical font weight (egui 0.30 has no `FontWeight`; mapped to `RichText::strong`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontWeight {
    Normal,
    Medium,
    SemiBold,
    Bold,
}

impl FontWeight {
    /// Apply this weight to a `RichText` run.
    pub fn apply(self, text: egui::RichText) -> egui::RichText {
        match self {
            FontWeight::Normal => text,
            FontWeight::Medium | FontWeight::SemiBold | FontWeight::Bold => text.strong(),
        }
    }
}

/// Border radius scale with 5 levels
#[derive(Debug, Clone, Copy)]
pub struct Radius {
    pub none: f32,
    pub sm: f32,
    pub md: f32,
    pub lg: f32,
    pub full: f32,
}

impl Default for Radius {
    fn default() -> Self {
        Self::new()
    }
}

impl Radius {
    pub fn new() -> Self {
        Self {
            none: generated_number(&generated::RADIUS, "none"),
            sm: generated_number(&generated::RADIUS, "sm"),
            md: generated_number(&generated::RADIUS, "md"),
            lg: generated_number(&generated::RADIUS, "lg"),
            full: generated_number(&generated::RADIUS, "full"),
        }
    }
}

/// Shadow scale with 4 levels
#[derive(Debug, Clone, Copy)]
pub struct Shadow {
    pub none: ShadowValue,
    pub sm: ShadowValue,
    pub md: ShadowValue,
    pub lg: ShadowValue,
}

impl Default for Shadow {
    fn default() -> Self {
        Self::new()
    }
}

fn shadow_value(name: &str) -> ShadowValue {
    let (_, layers) = generated::SHADOW
        .iter()
        .find(|(key, _)| *key == name)
        .unwrap_or_else(|| panic!("missing generated shadow {name}"));
    match layers.len() {
        0 => ShadowValue::none(),
        1 => {
            let (x, y, blur, spread, r, g, b, a) = layers[0];
            ShadowValue::new(x, y, blur, spread, a).with_rgb(r, g, b)
        }
        2 => {
            let (x, y, blur, spread, r, g, b, a) = layers[0];
            let (_, _, blur2, spread2, _, _, _, a2) = layers[1];
            ShadowValue::new_double(x, y, blur, spread, a, blur2, spread2, a2).with_rgb(r, g, b)
        }
        _ => panic!("unsupported generated shadow layer count for {name}"),
    }
}

impl Shadow {
    pub fn new() -> Self {
        Self {
            none: shadow_value("none"),
            sm: shadow_value("sm"),
            md: shadow_value("md"),
            lg: shadow_value("lg"),
        }
    }
}

/// Second CSS box-shadow layer (kept so generation is lossless).
#[derive(Debug, Clone, Copy)]
pub struct ShadowLayer {
    pub blur: f32,
    pub spread: f32,
    pub color_a: f32,
}

/// Shadow value representation
#[derive(Debug, Clone, Copy)]
pub struct ShadowValue {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color_r: f32,
    pub color_g: f32,
    pub color_b: f32,
    pub color_a: f32,
    pub second: Option<ShadowLayer>,
}

impl ShadowValue {
    pub fn none() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            blur: 0.0,
            spread: 0.0,
            color_r: 0.0,
            color_g: 0.0,
            color_b: 0.0,
            color_a: 0.0,
            second: None,
        }
    }

    pub fn new(x: f32, y: f32, blur: f32, spread: f32, color_a: f32) -> Self {
        Self {
            x,
            y,
            blur,
            spread,
            color_r: 0.0,
            color_g: 0.0,
            color_b: 0.0,
            color_a,
            second: None,
        }
    }

    #[allow(clippy::too_many_arguments)] // mirrors CSS box-shadow's two-layer shape
    pub fn new_double(
        x: f32,
        y: f32,
        blur1: f32,
        spread1: f32,
        color_a1: f32,
        blur2: f32,
        spread2: f32,
        color_a2: f32,
    ) -> Self {
        Self {
            x,
            y,
            blur: blur1,
            spread: spread1,
            color_r: 0.0,
            color_g: 0.0,
            color_b: 0.0,
            color_a: color_a1,
            second: Some(ShadowLayer {
                blur: blur2,
                spread: spread2,
                color_a: color_a2,
            }),
        }
    }

    fn with_rgb(mut self, r: f32, g: f32, b: f32) -> Self {
        self.color_r = r;
        self.color_g = g;
        self.color_b = b;
        self
    }

    pub fn as_egui(&self) -> egui::epaint::Shadow {
        egui::epaint::Shadow {
            color: egui::Color32::from_rgba_unmultiplied(
                (self.color_r * 255.0) as u8,
                (self.color_g * 255.0) as u8,
                (self.color_b * 255.0) as u8,
                (self.color_a * 255.0) as u8,
            ),
            offset: egui::vec2(self.x, self.y),
            blur: self.blur,
            spread: self.spread,
        }
    }
}

/// Complete design tokens collection
#[derive(Debug, Clone)]
pub struct DesignTokens {
    pub colors: ColorPalette,
    pub spacing: SpacingScale,
    pub typography: TypographyScale,
    pub radius: Radius,
    pub shadow: Shadow,
}

impl DesignTokens {
    pub fn new() -> Self {
        Self {
            colors: ColorPalette::new(),
            spacing: SpacingScale::new(),
            typography: TypographyScale::new(),
            radius: Radius::new(),
            shadow: Shadow::new(),
        }
    }

    /// Resolve a semantic role with the same name as the CSS variable
    /// (`--sc-<role>`) for the requested theme.
    pub fn semantic(&self, role: &str, is_dark: bool) -> Color {
        let table = if is_dark {
            generated::SEMANTIC_DARK
        } else {
            generated::SEMANTIC_LIGHT
        };
        let (_, hue, value) = table
            .iter()
            .find(|(name, _, _)| *name == role)
            .unwrap_or_else(|| panic!("unknown semantic token role {role}"));
        if hue.is_empty() {
            Color::from_hex(value)
        } else {
            let shade = SHADES
                .iter()
                .position(|shade| *shade == *value)
                .unwrap_or_else(|| panic!("unknown shade {value} for semantic role {role}"));
            match *hue {
                "primary" => self.colors.primary[shade],
                "secondary" => self.colors.secondary[shade],
                "accent" => self.colors.accent[shade],
                "success" => self.colors.success[shade],
                "warning" => self.colors.warning[shade],
                "error" => self.colors.error[shade],
                "neutral" => self.colors.neutral[shade],
                other => panic!("unknown generated palette hue {other}"),
            }
        }
    }

    /// Get body text color for current theme
    pub fn body_text(&self, is_dark: bool) -> Color {
        self.semantic("fg", is_dark)
    }

    /// Get background color for current theme
    pub fn background(&self, is_dark: bool) -> Color {
        self.semantic("bg", is_dark)
    }

    /// Check if color contrast meets WCAG AA requirements
    pub fn check_contrast(&self, fg: Color, bg: Color) -> bool {
        fg.contrast_ratio(&bg) >= generated::A11Y_CONTRAST_NORMAL
    }
}

const SHADES: [&str; 11] = [
    "50", "100", "200", "300", "400", "500", "600", "700", "800", "900", "950",
];

impl Default for DesignTokens {
    fn default() -> Self {
        Self::new()
    }
}
