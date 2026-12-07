//! S4-ui-P04: one contrast gate for both renderers, driven by tokens.toml.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use strangecoin_ui::tokens::{Color, DesignTokens};
use strangecoin_ui::tokens_generated as generated;

const ROLES: [&str; 18] = [
    "bg",
    "surface",
    "surface-alt",
    "fg",
    "muted",
    "border",
    "primary",
    "primary-fg",
    "success-fg",
    "warning-fg",
    "error-fg",
    "danger",
    "danger-fg",
    "info-fg",
    "success-bg",
    "warning-bg",
    "error-bg",
    "info-bg",
];

const PAIRS: [(&str, &str); 11] = [
    ("fg", "bg"),
    ("muted", "surface"),
    ("primary-fg", "primary"),
    ("success-fg", "success-bg"),
    ("warning-fg", "warning-bg"),
    ("error-fg", "error-bg"),
    ("danger-fg", "danger"),
    ("info-fg", "info-bg"),
    ("fg", "surface-alt"),
    ("fg", "surface"),
    ("muted", "bg"),
];

fn root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(Path::parent)
        .expect("crate lives in <root>/crates/<name>")
        .to_path_buf()
}

fn css_block(css: &str, selector: &str) -> HashMap<String, String> {
    let mut inside = false;
    let mut roles = HashMap::new();
    for line in css.lines() {
        if line.trim() == format!("{selector} {{") {
            inside = true;
            continue;
        }
        if inside && line.trim() == "}" {
            break;
        }
        if inside {
            let trimmed = line.trim();
            if let Some((name, value)) = trimmed
                .strip_prefix("--sc-")
                .and_then(|rest| rest.split_once(':'))
            {
                roles.insert(
                    name.trim().to_string(),
                    value.trim().trim_end_matches(';').to_string(),
                );
            }
        }
    }
    roles
}

fn resolve_css(value: &str, css_vars: &HashMap<String, String>) -> String {
    let reference = value
        .strip_prefix("var(--sc-")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(value);
    css_vars
        .get(reference)
        .map(|resolved| resolve_css(resolved, css_vars))
        .unwrap_or_else(|| value.to_string())
}

#[test]
fn semantic_roles_and_contrast_match_for_both_renderers() {
    let root = root();
    let toml_text = std::fs::read_to_string(root.join("assets/design/tokens.toml"))
        .expect("tokens.toml is the single source of truth");
    let source: toml::Value = toml::from_str(&toml_text).expect("valid tokens.toml");
    let css = std::fs::read_to_string(root.join("tools/web-kit/tokens.css"))
        .expect("generated tokens.css");
    let tokens = DesignTokens::new();
    let threshold = source["a11y"]["contrast_normal"]
        .as_float()
        .expect("numeric contrast_normal") as f32;
    assert!((threshold - generated::A11Y_CONTRAST_NORMAL).abs() < f32::EPSILON);
    assert!((WCAG_AA_THRESHOLD - threshold).abs() < f32::EPSILON);

    let light = css_block(&css, ":root");
    let dark = css_block(&css, ":root[data-theme=\"dark\"]");
    for vars in [&light, &dark] {
        for role in ROLES {
            assert!(
                vars.contains_key(role),
                "missing --sc-{role} in CSS theme block"
            );
        }
    }

    for (is_dark, vars) in [(false, &light), (true, &dark)] {
        for role in ROLES {
            let css_value = resolve_css(
                vars.get(role)
                    .unwrap_or_else(|| panic!("missing --sc-{role}")),
                &light,
            );
            let egui_value = tokens.semantic(role, is_dark).as_css_hex();
            assert_eq!(
                css_value, egui_value,
                "semantic role {role} differs between web and egui (dark={is_dark})"
            );
        }

        for (foreground, background) in PAIRS {
            let fg = Color::from_hex(&resolve_css(vars.get(foreground).unwrap(), &light));
            let bg = Color::from_hex(&resolve_css(vars.get(background).unwrap(), &light));
            let web_ratio = fg.contrast_ratio(&bg);
            let egui_ratio = tokens
                .semantic(foreground, is_dark)
                .contrast_ratio(&tokens.semantic(background, is_dark));
            assert!(
                web_ratio >= threshold && egui_ratio >= threshold,
                "{foreground} on {background} (dark={is_dark}): web {web_ratio:.2}:1, \
                 egui {egui_ratio:.2}:1, required {threshold:.1}:1"
            );
        }
    }
}

const WCAG_AA_THRESHOLD: f32 = strangecoin_ui::accessibility::WCAG_AA_CONTRAST;
