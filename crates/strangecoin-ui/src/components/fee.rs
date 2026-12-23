//! Fee-market visualization components (S5-ui-P01, ADR-0036 Amendment F).
//!
//! Colors come exclusively from `ThemeManager` / generated design tokens — no
//! hand-duplicated palette literals (`check_token_duplicates.py` gate).

use crate::accessibility::WidgetProbe;
use crate::focus::WidgetMeta;
use crate::theme::ThemeManager;
use eframe::egui;

/// Deterministic fee history chart (base fee + tip percentiles).
pub struct FeeChart {
    id: String,
    title: String,
    series: Vec<(String, Vec<u64>)>,
}

impl FeeChart {
    pub fn new(id: &str, title: impl Into<String>) -> Self {
        FeeChart {
            id: id.to_string(),
            title: title.into(),
            series: Vec::new(),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn series(mut self, name: impl Into<String>, values: Vec<u64>) -> Self {
        self.series.push((name.into(), values));
        self
    }

    pub fn a11y_probe(&self, theme: &ThemeManager) -> WidgetProbe {
        let colors = theme.colors();
        WidgetProbe::non_interactive(
            WidgetMeta::new("fee-chart", "img", self.title.clone()),
            colors.text,
            colors.surface,
        )
    }

    pub fn show(&self, ui: &mut egui::Ui, theme_manager: &ThemeManager) {
        let colors = theme_manager.colors();
        let tokens = theme_manager.tokens();
        ui.label(
            egui::RichText::new(&self.title)
                .size(tokens.typography.lg.size)
                .strong(),
        );
        egui::Frame::default()
            .fill(colors.surface.as_egui())
            .rounding(egui::Rounding::same(tokens.radius.md))
            .inner_margin(egui::Margin::same(tokens.spacing.base))
            .show(ui, |ui| {
                if self.series.is_empty() || self.series.iter().all(|(_, v)| v.is_empty()) {
                    ui.label(egui::RichText::new("—").color(colors.text_secondary.as_egui()));
                    return;
                }
                let max = self
                    .series
                    .iter()
                    .flat_map(|(_, values)| values.iter().copied())
                    .max()
                    .unwrap_or(1)
                    .max(1) as f32;
                for (name, values) in &self.series {
                    ui.label(egui::RichText::new(name).color(colors.text_secondary.as_egui()));
                    ui.horizontal(|ui| {
                        for value in values {
                            let ratio = (*value as f32 / max).clamp(0.0, 1.0);
                            ui.add_sized(
                                [tokens.spacing._2xl, tokens.spacing.lg],
                                egui::ProgressBar::new(ratio)
                                    .fill(colors.primary.as_egui())
                                    .text(format!("{value}")),
                            );
                        }
                    });
                    if let Some(last) = values.last() {
                        ui.label(format!("{name}: {last}"));
                    }
                }
            });
    }
}

/// Gas usage gauge with explicit textual status (WCAG AA "use of color").
pub struct Gauge {
    id: String,
    label: String,
    value: u64,
    max: u64,
    target: Option<u64>,
}

impl Gauge {
    pub fn new(id: &str, label: impl Into<String>, value: u64, max: u64) -> Self {
        Gauge {
            id: id.to_string(),
            label: label.into(),
            value,
            max: max.max(1),
            target: None,
        }
    }

    pub fn target(mut self, target: u64) -> Self {
        self.target = Some(target);
        self
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn a11y_probe(&self, theme: &ThemeManager) -> WidgetProbe {
        let colors = theme.colors();
        WidgetProbe::non_interactive(
            WidgetMeta::new(&self.id, "meter", self.label.clone()),
            colors.text,
            colors.surface,
        )
    }

    pub fn show(&self, ui: &mut egui::Ui, theme_manager: &ThemeManager) {
        let colors = theme_manager.colors();
        let tokens = theme_manager.tokens();
        let ratio = (self.value as f32 / self.max as f32).clamp(0.0, 1.0);
        egui::Frame::default()
            .fill(colors.surface.as_egui())
            .rounding(egui::Rounding::same(tokens.radius.md))
            .inner_margin(egui::Margin::same(tokens.spacing.base))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new(&self.label)
                        .size(tokens.typography.lg.size)
                        .strong(),
                );
                let mut bar = egui::ProgressBar::new(ratio)
                    .fill(colors.primary.as_egui())
                    .desired_width(tokens.spacing._3xl * 12.0);
                if let Some(target) = self.target {
                    bar = bar.text(format!("{} / {} (target {})", self.value, self.max, target));
                } else {
                    bar = bar.text(format!("{} / {}", self.value, self.max));
                }
                ui.add(bar);
            });
    }
}
