//! S5-ui-P02: Account Abstraction screen WCAG AA gate (invariant #27).

use std::path::PathBuf;
use strangecoin_ui::accessibility::{AccessibilityCIGate, AccessibilityTestSuite, WidgetProbe};
use strangecoin_ui::screens::AaScreen;
use strangecoin_ui::theme::{Theme, ThemeManager};

fn theme(kind: Theme) -> ThemeManager {
    ThemeManager::with_theme(PathBuf::from("target/aa-a11y-config.toml"), kind)
}

fn probes(manager: &ThemeManager) -> Vec<WidgetProbe> {
    AaScreen::new().a11y_probes(manager)
}

#[test]
fn aa_screen_pass_wcag_aa_in_light_and_dark() {
    for (variant, kind) in [("light", Theme::Light), ("dark", Theme::Dark)] {
        let manager = theme(kind);
        let widgets = probes(&manager);
        assert!(
            widgets.len() >= 18,
            "{variant}: AA screen must expose all tab and status controls"
        );

        let mut suite = AccessibilityTestSuite::new();
        for (index, probe) in widgets.into_iter().enumerate() {
            suite.register_component_test(format!("aa/{variant}/{index}"), probe);
        }
        let results = suite.run_all();
        let report = AccessibilityCIGate::new().generate_ci_report(&results);
        assert!(
            AccessibilityCIGate::new().check_compliance(&results),
            "aa ({variant}) must pass the WCAG AA CI gate:\n{report}"
        );
    }
}

#[test]
fn aa_screen_audits_all_tabs_and_live_status_groups() {
    let manager = theme(Theme::Light);
    let probes = probes(&manager);
    let names: Vec<&str> = probes
        .iter()
        .map(|probe| probe.meta.name.as_str())
        .collect();
    for required in [
        "aa-tab-session-keys",
        "aa-tab-recovery",
        "aa-tab-paymaster",
        "aa-tab-lifecycle",
        "aa-session-status",
        "aa-paymaster-quota",
        "aa-lifecycle-state",
    ] {
        assert!(
            names.contains(&required),
            "AA screen must expose `{required}` probe"
        );
    }
}
