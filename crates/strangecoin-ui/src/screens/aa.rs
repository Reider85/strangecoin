//! Account Abstraction screen (S5-ui-P02, ADR-0036 Amendment G).
//!
//! Four tabs over the `AaBackend` seam: session keys (create with
//! `(target, method)` scope and block-height TTL, use, revoke), social recovery
//! wizard (guardians + threshold), paymaster quota/deposit, and UserOp
//! lifecycle. Every unavailable branch is rendered as explicit text — no
//! fabricated key, guardian or sponsor state.

use crate::aa::{recovery_ready, session_key_active, USEROP_STATES};
use crate::accessibility::WidgetProbe;
use crate::backend::{
    AaBackend, MockAaBackend, PaymasterQuotaView, RecoveryState, SessionKeyRecord,
    UserOpLifecycleRow,
};
use crate::components::Card;
use crate::focus::{self, WidgetMeta};
use crate::i18n::Localization;
use crate::screens::settings::{action_button, interactive_probe, status_probe, StatusText};
use crate::screens::Screen;
use crate::theme::ThemeManager;
use eframe::egui;
use std::sync::Arc;

const MAX_KEYS: usize = 32;
const MAX_LIFECYCLE_ROWS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AaTab {
    SessionKeys,
    Recovery,
    Paymaster,
    Lifecycle,
}

impl AaTab {
    pub const ALL: [AaTab; 4] = [
        AaTab::SessionKeys,
        AaTab::Recovery,
        AaTab::Paymaster,
        AaTab::Lifecycle,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::SessionKeys => "session-keys",
            Self::Recovery => "recovery",
            Self::Paymaster => "paymaster",
            Self::Lifecycle => "lifecycle",
        }
    }

    fn label(self, loc: &Localization) -> String {
        match self {
            Self::SessionKeys => loc.aa_tab_session_keys(),
            Self::Recovery => loc.aa_tab_recovery(),
            Self::Paymaster => loc.aa_tab_paymaster(),
            Self::Lifecycle => loc.aa_tab_lifecycle(),
        }
    }
}

pub struct AaScreen {
    backend: Arc<dyn AaBackend>,
    pub active_tab: AaTab,
    pub height: u64,
    pub target: String,
    pub method: String,
    pub ttl_blocks: String,
    pub new_owner: String,
    pub guardian: String,
    pub signature_hex: String,
    status: Option<StatusText>,
    keys: Vec<SessionKeyRecord>,
    recovery: Option<RecoveryState>,
    lifecycle: Vec<UserOpLifecycleRow>,
    paymaster: Option<PaymasterQuotaView>,
}

impl AaScreen {
    pub fn new() -> Self {
        Self::with_backend(Arc::new(MockAaBackend::new()))
    }

    pub fn with_backend(backend: Arc<dyn AaBackend>) -> Self {
        let mut screen = Self {
            backend,
            active_tab: AaTab::SessionKeys,
            height: 100,
            target: "0x08".into(),
            method: "a9059cbb".into(),
            ttl_blocks: "1000".into(),
            new_owner: String::new(),
            guardian: String::new(),
            signature_hex: String::new(),
            status: None,
            keys: Vec::new(),
            recovery: None,
            lifecycle: Vec::new(),
            paymaster: None,
        };
        screen.refresh();
        screen
    }

    pub fn set_backend(&mut self, backend: Arc<dyn AaBackend>) {
        self.backend = backend;
        self.status = None;
        self.refresh();
    }

    pub fn set_height(&mut self, height: u64) {
        self.height = height;
        self.refresh();
    }

    pub fn set_active_tab(&mut self, tab: AaTab) {
        self.active_tab = tab;
    }

    pub fn status(&self) -> Option<&StatusText> {
        self.status.as_ref()
    }

    pub fn keys(&self) -> &[SessionKeyRecord] {
        &self.keys
    }

    pub fn lifecycle(&self) -> &[UserOpLifecycleRow] {
        &self.lifecycle
    }

    pub fn recovery(&self) -> Option<&RecoveryState> {
        self.recovery.as_ref()
    }

    pub fn paymaster(&self) -> Option<&PaymasterQuotaView> {
        self.paymaster.as_ref()
    }

    /// Explicit pull so display never hides a backend failure behind stale
    /// success text.
    pub fn refresh(&mut self) {
        let mut keys = self.backend.session_keys(self.height).unwrap_or_default();
        keys.sort_by(|a, b| a.id.cmp(&b.id));
        keys.truncate(MAX_KEYS);
        self.keys = keys;
        self.recovery = self.backend.recovery_state().ok();
        let mut lifecycle = self.backend.userop_lifecycle().unwrap_or_default();
        lifecycle.sort_by(|a, b| {
            b.height
                .cmp(&a.height)
                .then_with(|| a.hash.cmp(&b.hash))
                .then_with(|| a.state.cmp(b.state))
        });
        lifecycle.truncate(MAX_LIFECYCLE_ROWS);
        self.lifecycle = lifecycle;
        self.paymaster = self.backend.paymaster("").ok();
    }

    pub fn create_key(&mut self, loc: &Localization) {
        let ttl = match self.ttl_blocks.trim().parse::<u64>() {
            Ok(value) if value > 0 => value,
            _ => {
                self.status = Some(StatusText::error(loc, "TTL must be a positive block count"));
                return;
            }
        };
        self.status = Some(
            match self
                .backend
                .create_session_key(self.target.trim(), self.method.trim(), ttl)
            {
                Ok(_) => {
                    self.refresh();
                    StatusText::saved(loc)
                }
                Err(err) => StatusText::error(loc, &err.to_string()),
            },
        );
    }

    pub fn revoke_key(&mut self, id: &str, loc: &Localization) {
        self.status = Some(match self.backend.revoke_session_key(id) {
            Ok(_) => {
                self.refresh();
                StatusText::saved(loc)
            }
            Err(err) => StatusText::error(loc, &err.to_string()),
        });
    }

    pub fn use_key(&mut self, id: &str, loc: &Localization) {
        self.status = Some(
            match self.backend.use_session_key(
                id,
                self.target.trim(),
                self.method.trim(),
                self.height,
            ) {
                Ok(_) => StatusText::saved(loc),
                Err(err) => StatusText::error(loc, &err.to_string()),
            },
        );
    }

    pub fn submit_recovery(&mut self, loc: &Localization) {
        let approvals = if self.guardian.trim().is_empty() || self.signature_hex.trim().is_empty() {
            Vec::new()
        } else {
            vec![(
                self.guardian.trim().to_string(),
                self.signature_hex.trim().to_string(),
            )]
        };
        self.status = Some(
            match self
                .backend
                .submit_recovery(self.new_owner.trim(), &approvals)
            {
                Ok(_) => {
                    self.refresh();
                    StatusText::saved(loc)
                }
                Err(err) => StatusText::error(loc, &err.to_string()),
            },
        );
    }

    pub fn a11y_probes(&self, theme: &ThemeManager) -> Vec<WidgetProbe> {
        let loc = Localization::new();
        let mut probes = Vec::new();
        for tab in AaTab::ALL {
            probes.push(interactive_probe(
                &format!("aa-tab-{}", tab.id()),
                "tab",
                tab.label(&loc),
                theme,
            ));
        }
        probes.push(Card::new().title(loc.aa_title()).a11y_probe(theme));
        probes.push(status_probe(
            "aa-session-status",
            loc.aa_session_status(),
            theme,
        ));
        for (id, label) in [
            ("aa-session-target", loc.aa_session_target()),
            ("aa-session-method", loc.aa_session_method()),
            ("aa-session-ttl", loc.aa_session_ttl()),
            ("aa-session-create", loc.aa_session_create()),
            ("aa-session-active", loc.aa_session_active()),
            ("aa-recovery-new-owner", loc.aa_recovery_new_owner()),
            ("aa-recovery-submit", loc.aa_recovery_submit()),
            ("aa-recovery-guardians", loc.aa_recovery_guardians()),
            ("aa-paymaster-contract", loc.aa_paymaster_contract()),
            ("aa-paymaster-deposit", loc.aa_paymaster_deposit()),
            ("aa-paymaster-quota", loc.aa_paymaster_quota()),
            ("aa-lifecycle-state", loc.aa_lifecycle_state()),
            ("aa-lifecycle-sponsor", loc.aa_lifecycle_sponsor()),
        ] {
            probes.push(status_probe(id, label, theme));
        }
        probes
    }

    pub fn render(
        &mut self,
        ctx: &egui::Context,
        theme_manager: &ThemeManager,
        localization: &Localization,
    ) {
        egui::CentralPanel::default().show(ctx, |ui| {
            Screen::show(self, ui, theme_manager, localization);
        });
    }

    fn text_input(
        id: &str,
        label: &str,
        value: &mut String,
        ui: &mut egui::Ui,
        theme: &ThemeManager,
    ) {
        let colors = theme.colors();
        ui.label(egui::RichText::new(label).strong());
        let meta = WidgetMeta::new(id, "textbox", label);
        let response = ui
            .push_id(focus::widget_id(&meta), |ui| {
                ui.add(
                    egui::TextEdit::singleline(value)
                        .min_size(focus::min_touch_size(egui::Vec2::ZERO)),
                )
            })
            .inner;
        focus::apply_focus_ring(ui, &response, colors.text.as_egui());
    }

    fn show_session_keys(&mut self, ui: &mut egui::Ui, theme: &ThemeManager, loc: &Localization) {
        Card::new()
            .title(loc.aa_session_active())
            .show_with(ui, theme, |ui| {
                Self::text_input(
                    "aa-session-target",
                    &loc.aa_session_target(),
                    &mut self.target,
                    ui,
                    theme,
                );
                Self::text_input(
                    "aa-session-method",
                    &loc.aa_session_method(),
                    &mut self.method,
                    ui,
                    theme,
                );
                Self::text_input(
                    "aa-session-ttl",
                    &loc.aa_session_ttl(),
                    &mut self.ttl_blocks,
                    ui,
                    theme,
                );
                if action_button(&loc.aa_session_create(), "aa-session-create", ui, theme) {
                    self.create_key(loc);
                }
                ui.label(format!("{}: {}", loc.aa_session_status(), self.height));
                if self.keys.is_empty() {
                    ui.label(loc.aa_session_none());
                }
                for key in self.keys.clone() {
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{} | {} {} | {} {}",
                            key.id,
                            key.target,
                            key.method,
                            loc.aa_session_valid_until(),
                            key.valid_until_height
                        ));
                        let active = session_key_active(&key, self.height);
                        ui.label(if active { loc.success() } else { loc.error() });
                        if action_button(&loc.aa_session_use(), "aa-session-use", ui, theme) {
                            self.use_key(&key.id, loc);
                        }
                        if action_button(&loc.aa_session_revoke(), "aa-session-revoke", ui, theme) {
                            self.revoke_key(&key.id, loc);
                        }
                    });
                }
            });
    }

    fn show_recovery(&mut self, ui: &mut egui::Ui, theme: &ThemeManager, loc: &Localization) {
        Card::new()
            .title(loc.aa_recovery_guardians())
            .show_with(ui, theme, |ui| {
                let Some(state) = self.recovery.clone() else {
                    ui.label(loc.aa_recovery_unavailable());
                    return;
                };
                if !state.available {
                    ui.label(loc.aa_recovery_unavailable());
                    return;
                }
                ui.label(format!(
                    "{}: {}",
                    loc.aa_recovery_threshold(),
                    state.threshold
                ));
                ui.label(format!(
                    "{}: {}/{}",
                    loc.aa_recovery_approvals(),
                    crate::aa::distinct_approvals(&state.guardians),
                    state.guardians.len()
                ));
                for guardian in &state.guardians {
                    ui.label(format!(
                        "{} | {}",
                        guardian.address,
                        if guardian.approved {
                            loc.success()
                        } else {
                            loc.warning()
                        }
                    ));
                }
                if recovery_ready(&state) {
                    ui.label(loc.aa_recovery_ready());
                }
                Self::text_input(
                    "aa-recovery-new-owner",
                    &loc.aa_recovery_new_owner(),
                    &mut self.new_owner,
                    ui,
                    theme,
                );
                Self::text_input(
                    "aa-recovery-guardian-input",
                    &loc.aa_recovery_guardians(),
                    &mut self.guardian,
                    ui,
                    theme,
                );
                Self::text_input(
                    "aa-recovery-signature",
                    &loc.aa_recovery_approvals(),
                    &mut self.signature_hex,
                    ui,
                    theme,
                );
                if action_button(&loc.aa_recovery_submit(), "aa-recovery-submit", ui, theme) {
                    self.submit_recovery(loc);
                }
            });
    }

    fn show_paymaster(&self, ui: &mut egui::Ui, theme: &ThemeManager, loc: &Localization) {
        Card::new()
            .title(loc.aa_tab_paymaster())
            .show_with(ui, theme, |ui| {
                let Some(policy) = self.paymaster.as_ref().filter(|view| view.available) else {
                    ui.label(loc.aa_paymaster_unavailable());
                    return;
                };
                for (label, value) in [
                    (loc.aa_paymaster_contract(), policy.contract.clone()),
                    (loc.aa_paymaster_floor(), policy.deposit_floor.to_string()),
                    (
                        loc.aa_paymaster_deposit(),
                        policy
                            .deposit
                            .map(|d| d.to_string())
                            .unwrap_or_else(|| loc.aa_paymaster_unavailable()),
                    ),
                    (
                        loc.aa_paymaster_quota(),
                        format!("{} / {}", policy.quota_used, policy.per_agent_quota),
                    ),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(label).strong());
                        ui.label(value);
                    });
                }
            });
    }

    fn show_lifecycle(&self, ui: &mut egui::Ui, theme: &ThemeManager, loc: &Localization) {
        Card::new()
            .title(loc.aa_tab_lifecycle())
            .show_with(ui, theme, |ui| {
                if self.lifecycle.is_empty() {
                    ui.label(loc.aa_lifecycle_empty());
                    return;
                }
                ui.label(format!(
                    "{} | {} | {} | {}",
                    loc.aa_lifecycle_hash(),
                    loc.aa_lifecycle_state(),
                    loc.aa_lifecycle_height(),
                    loc.aa_lifecycle_sponsor()
                ));
                for row in &self.lifecycle {
                    let known = USEROP_STATES.contains(&row.state);
                    ui.label(format!(
                        "{} | {} | {} | {}",
                        row.hash,
                        row.state,
                        row.height,
                        row.sponsor.as_deref().unwrap_or("-")
                    ));
                    if !known {
                        ui.label(loc.error());
                    }
                    if let Some(reason) = &row.reason {
                        ui.label(reason);
                    }
                }
            });
    }
}

impl Default for AaScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen for AaScreen {
    fn show(
        &mut self,
        ui: &mut egui::Ui,
        theme_manager: &ThemeManager,
        localization: &Localization,
    ) {
        let tokens = theme_manager.tokens();
        ui.label(
            egui::RichText::new(localization.aa_title())
                .size(tokens.typography.xl.size)
                .strong(),
        );
        ui.add_space(tokens.spacing.lg);

        ui.horizontal(|ui| {
            for tab in AaTab::ALL {
                if action_button(&tab.label(localization), tab.id(), ui, theme_manager) {
                    self.active_tab = tab;
                }
            }
        });

        match self.active_tab {
            AaTab::SessionKeys => self.show_session_keys(ui, theme_manager, localization),
            AaTab::Recovery => self.show_recovery(ui, theme_manager, localization),
            AaTab::Paymaster => self.show_paymaster(ui, theme_manager, localization),
            AaTab::Lifecycle => self.show_lifecycle(ui, theme_manager, localization),
        }

        if let Some(status) = &self.status {
            let colors = theme_manager.colors();
            let color = if status.is_error() {
                colors.error.as_egui()
            } else {
                colors.success.as_egui()
            };
            ui.label(egui::RichText::new(status.text()).color(color));
        }
    }

    fn title(&self, localization: &Localization) -> String {
        localization.aa_title()
    }

    fn on_back(&mut self) {}

    fn can_navigate_back(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aa_screen_probes_pass_a11y_gate() {
        use crate::accessibility::{AccessibilityCIGate, AccessibilityTestSuite};
        let screen = AaScreen::new();
        for theme_name in ["light", "dark"] {
            let theme = ThemeManager::with_theme(
                std::path::PathBuf::from("nonexistent.toml"),
                crate::theme::Theme::from_config_str(theme_name).unwrap(),
            );
            let probes = screen.a11y_probes(&theme);
            let mut suite = AccessibilityTestSuite::new();
            for (index, probe) in probes.into_iter().enumerate() {
                suite.register_component_test(format!("aa/{theme_name}/{index}"), probe);
            }
            assert!(AccessibilityCIGate::new().check_compliance(&suite.run_all()));
        }
    }

    #[test]
    fn aa_screen_refresh_uses_height_based_ttl() {
        let mut screen = AaScreen::new();
        assert_eq!(screen.keys().len(), 1);
        screen.set_height(201);
        assert!(screen.keys().is_empty());
        assert_eq!(screen.lifecycle().len(), 3);
    }
}
