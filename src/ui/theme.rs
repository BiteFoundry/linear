//! Linear-inspired semantic palette wrapping `bitefoundry-theme v0.5.0`
//! with Linear Indigo (`#5E6AD2`) brand DNA, priority/workflow colors, and `--no-color` support.

use bitefoundry_theme::{
    builtin_theme, detect_terminal_tier, discover_themes, editorial_light, midnight_dark,
    no_color as no_color_tokens, normalize_theme_id, BrandAccent, SemanticStyles,
    TerminalColorTier, ThemeCatalog, ThemeTokens,
};
use bitefoundry_tui_chrome::FrameStyles;
use ratatui::style::{Color, Modifier, Style};

use crate::models::WorkflowStateType;

/// Default Linear dark theme identifier.
pub const THEME_LINEAR_DARK: &str = "linear-dark";
/// Linear light theme identifier.
pub const THEME_LINEAR_LIGHT: &str = "linear-light";

/// Linear signature Indigo `#5E6AD2` brand accent table.
pub const LINEAR_BRAND: BrandAccent = BrandAccent {
    primary_light: Color::Rgb(94, 106, 210), // Linear Indigo #5E6AD2
    primary_dark: Color::Rgb(126, 138, 240), // Luminous Linear Indigo #7E8AF0
    secondary_light: Color::Rgb(59, 130, 246), // Issue Blue #3B82F6
    secondary_dark: Color::Rgb(96, 165, 250), // Soft Issue Blue #60A5FA
    tertiary_light: Color::Rgb(16, 185, 129), // Done Emerald #10B981
    tertiary_dark: Color::Rgb(52, 211, 153), // Bright Emerald #34D399
    pill_fg_light: Color::Rgb(67, 56, 202),
    pill_bg_light: Color::Rgb(238, 242, 255),
    pill_fg_dark: Color::Rgb(199, 210, 254),
    pill_bg_dark: Color::Rgb(35, 40, 74),
    pill_hover_fg_light: Color::Rgb(255, 255, 255),
    pill_hover_bg_light: Color::Rgb(94, 106, 210),
    pill_hover_fg_dark: Color::Rgb(15, 17, 26),
    pill_hover_bg_dark: Color::Rgb(126, 138, 240),
    selected_fg_light: Color::Rgb(49, 46, 129),
    selected_bg_light: Color::Rgb(224, 231, 255),
    selected_fg_dark: Color::Rgb(238, 242, 255),
    selected_bg_dark: Color::Rgb(56, 64, 128),
};

fn linear_dark() -> ThemeTokens {
    ThemeTokens {
        bg_selected: LINEAR_BRAND.selected_bg_dark,
        selection_bg: LINEAR_BRAND.selected_bg_dark,
        ..midnight_dark()
    }
}

/// Resolved Linear semantic palette driving every pane, card, and modal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinearPalette {
    pub resolved_id: String,
    pub styles: SemanticStyles,
}

impl LinearPalette {
    /// Returns the built-in 16-theme catalog from `bitefoundry-theme`.
    #[must_use]
    pub fn builtin_catalog() -> ThemeCatalog {
        discover_themes(&[])
    }

    /// Resolves a theme name (`"linear-dark"`, `"linear-light"`, or any of the 16 built-in themes).
    #[must_use]
    pub fn resolve(
        requested: &str,
        catalog: &ThemeCatalog,
        no_color: bool,
        deterministic_truecolor: bool,
    ) -> Self {
        if no_color {
            let styles = SemanticStyles::new(no_color_tokens());
            return Self {
                resolved_id: "no-color".to_string(),
                styles,
            };
        }
        let tier = if deterministic_truecolor {
            TerminalColorTier::TrueColor
        } else {
            detect_terminal_tier()
        };
        let norm = normalize_theme_id(requested);
        if norm.is_empty() || norm == THEME_LINEAR_DARK || norm == "dark" {
            return Self::from_tokens_for_tier(THEME_LINEAR_DARK, linear_dark(), tier);
        }
        if norm == THEME_LINEAR_LIGHT || norm == "light" {
            return Self::from_tokens_for_tier(THEME_LINEAR_LIGHT, editorial_light(), tier);
        }
        if let Some(entry) = catalog.get(&norm) {
            return Self::from_tokens_for_tier(entry.id.clone(), entry.tokens.clone(), tier);
        }
        if let Some(tokens) = builtin_theme(&norm) {
            return Self::from_tokens_for_tier(norm, tokens, tier);
        }
        Self::from_tokens_for_tier(THEME_LINEAR_DARK, linear_dark(), tier)
    }

    #[must_use]
    pub fn from_tokens_for_tier(
        resolved_id: impl Into<String>,
        tokens: ThemeTokens,
        tier: TerminalColorTier,
    ) -> Self {
        let styles = SemanticStyles::with_brand_accent(tokens, LINEAR_BRAND).adapt_to_tier(tier);
        Self {
            resolved_id: resolved_id.into(),
            styles,
        }
    }

    #[must_use]
    pub fn tokens(&self) -> &ThemeTokens {
        self.styles.tokens()
    }

    #[must_use]
    pub fn frame_styles(&self) -> FrameStyles {
        FrameStyles::from_semantic(&self.styles)
    }

    #[must_use]
    pub fn no_color(&self) -> bool {
        self.tokens().no_color
    }

    #[must_use]
    pub fn canvas(&self) -> Style {
        let t = self.tokens();
        if t.no_color {
            return Style::default();
        }
        let mut s = Style::default().fg(t.fg_secondary);
        if t.bg_canvas != Color::Reset {
            s = s.bg(t.bg_canvas);
        }
        s
    }

    #[must_use]
    pub fn primary_bold(&self) -> Style {
        self.styles.primary_style().add_modifier(Modifier::BOLD)
    }

    #[must_use]
    pub fn primary(&self) -> Style {
        self.styles.primary_style()
    }

    #[must_use]
    pub fn body(&self) -> Style {
        self.styles.secondary_style()
    }

    #[must_use]
    pub fn muted(&self) -> Style {
        let t = self.tokens();
        if t.no_color {
            Style::default()
        } else {
            Style::default().fg(t.fg_muted)
        }
    }

    #[must_use]
    pub fn rule(&self) -> Style {
        self.styles.rule_style(false)
    }

    #[must_use]
    pub fn rule_focused(&self) -> Style {
        self.styles.rule_style(true)
    }

    #[must_use]
    pub fn selected(&self) -> Style {
        self.styles.editorial_selected_style()
    }

    #[must_use]
    pub fn hover(&self) -> Style {
        self.frame_styles().hover
    }

    #[must_use]
    pub fn accent(&self) -> Style {
        self.styles.accent_bold_style()
    }

    #[must_use]
    pub fn sub_accent(&self) -> Style {
        self.styles.sub_accent_style().add_modifier(Modifier::BOLD)
    }

    #[must_use]
    pub fn brand_pill(&self) -> Style {
        self.styles.brand_pill_style(false)
    }

    #[must_use]
    pub fn ok_pill(&self) -> Style {
        self.styles.ok_pill_style()
    }

    #[must_use]
    pub fn warn_pill(&self) -> Style {
        self.styles.warn_pill_style()
    }

    #[must_use]
    pub fn badge_ok(&self) -> Style {
        self.styles.success_style()
    }

    #[must_use]
    pub fn badge_warn(&self) -> Style {
        self.styles.warning_style()
    }

    #[must_use]
    pub fn badge_err(&self) -> Style {
        self.styles.error_style()
    }

    #[must_use]
    pub fn link(&self) -> Style {
        self.styles.link_style(true)
    }

    #[must_use]
    pub fn code_bg(&self) -> Style {
        let t = self.tokens();
        if t.no_color {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            let mut s = Style::default().fg(t.code_fg);
            if t.bg_code != Color::Reset {
                s = s.bg(t.bg_code);
            }
            s
        }
    }

    #[must_use]
    pub fn modal_surface(&self) -> Style {
        let t = self.tokens();
        if t.no_color {
            Style::default()
        } else if t.bg_elevated != Color::Reset {
            Style::default().bg(t.bg_elevated).fg(t.fg_primary)
        } else if t.bg_canvas != Color::Reset {
            Style::default().bg(t.bg_canvas).fg(t.fg_primary)
        } else {
            Style::default().fg(t.fg_primary)
        }
    }

    /// Semantic style for Linear numeric priority (`1`=Urgent .. `4`=Low, `0`=None).
    #[must_use]
    pub fn priority_style(&self, priority: i32) -> Style {
        if self.no_color() {
            return match priority {
                1 => Style::default().add_modifier(Modifier::BOLD),
                _ => Style::default(),
            };
        }
        match priority {
            1 => self.styles.error_style().add_modifier(Modifier::BOLD),
            2 => self.styles.warning_style().add_modifier(Modifier::BOLD),
            3 => self.styles.sub_accent_style(),
            4 => self.muted(),
            _ => self.muted(),
        }
    }

    /// Semantic style for a Linear workflow state category.
    #[must_use]
    pub fn state_style(&self, state_type: WorkflowStateType) -> Style {
        if self.no_color() {
            return Style::default();
        }
        match state_type {
            WorkflowStateType::Triage => self.styles.warning_style(),
            WorkflowStateType::Backlog => self.muted(),
            WorkflowStateType::Unstarted => self.primary(),
            WorkflowStateType::Started => self.styles.accent_bold_style(),
            WorkflowStateType::Completed => self.styles.success_style(),
            WorkflowStateType::Canceled | WorkflowStateType::Duplicate => self.muted(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bitefoundry_theme::quantize_color;

    #[test]
    fn status_picker_selection_stands_out_in_ansi_256() {
        let palette = LinearPalette::resolve(
            THEME_LINEAR_DARK,
            &LinearPalette::builtin_catalog(),
            false,
            true,
        );
        let tokens = palette.tokens();
        let tier = TerminalColorTier::Ansi256;
        let selected = quantize_color(tokens.bg_selected, tier);
        let elevated = quantize_color(tokens.bg_elevated, tier);
        assert_eq!(
            selected,
            quantize_color(LINEAR_BRAND.selected_bg_dark, tier)
        );
        assert_ne!(selected, elevated);
        assert!(matches!(selected, Color::Indexed(16..=231)));
        assert!(matches!(elevated, Color::Indexed(232..=255)));
    }
}
