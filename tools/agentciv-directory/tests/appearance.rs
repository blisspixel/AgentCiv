use std::collections::BTreeMap;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

fn linear(hex: &str) -> [f64; 3] {
    let channel = |start| {
        let value = f64::from(u8::from_str_radix(&hex[start..start + 2], 16).unwrap()) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    [channel(1), channel(3), channel(5)]
}

fn contrast(a: &str, b: &str) -> f64 {
    let luminance = |hex| {
        let [r, g, b] = linear(hex);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn all_appearance_palettes_have_readable_text_controls_selection_and_calm_accent() {
    let css = include_str!("../../../website/style.css");
    let mut palettes = Vec::new();
    for block in css
        .split("::selection")
        .next()
        .unwrap()
        .split(":root")
        .skip(1)
    {
        let (_, block) = block.split_once('{').unwrap();
        let (tokens, _) = block.split_once('}').unwrap();
        let palette: BTreeMap<_, _> = tokens
            .lines()
            .filter_map(|line| {
                let (name, value) = line.trim().trim_end_matches(';').split_once(": ")?;
                name.starts_with("--").then_some((name, value))
            })
            .collect();
        assert_eq!(palette.len(), 8);
        for background in ["--bg", "--surface"] {
            for foreground in ["--text", "--muted", "--accent"] {
                assert!(
                    contrast(palette[foreground], palette[background]) >= 4.5,
                    "{foreground} on {background}"
                );
            }
            assert!(contrast(palette["--border"], palette[background]) >= 3.0);
        }
        assert!(contrast(palette["--on-accent"], palette["--accent"]) >= 4.5);
        assert!(contrast(palette["--text"], palette["--selection"]) >= 4.5);
        palettes.push(palette);
    }
    assert_eq!(palettes.len(), 5);
    assert_eq!(palettes[1], palettes[2]);
    assert_ne!(palettes[0], palettes[3]);
    assert_ne!(palettes[0], palettes[4]);
    assert_ne!(palettes[3], palettes[4]);
    let [r, g, b] = linear(palettes[0]["--accent"]);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    let a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let b = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    assert!(a.hypot(b) <= 0.16);
    let rules = css.split("::selection").nth(1).unwrap();
    assert!(
        !rules.contains('#'),
        "colour literals belong in palette blocks"
    );
    assert!(css.contains("@media (prefers-color-scheme: light)"));
    assert!(css.contains("@media (prefers-reduced-motion: reduce)"));
    assert!(css.contains(".brand-mark { color: var(--accent)"));
}

#[test]
fn generated_pages_and_marks_follow_system_appearance_without_scripts() {
    let pages = [
        include_str!("../../../website/index.template.html"),
        include_str!("../../../website/connect.html"),
        include_str!("../../../website/worlds.template.html"),
        include_str!("../../../website/resources.template.html"),
        include_str!("../../../website/invitations.template.html"),
        include_str!("../../../website/research.template.html"),
        include_str!("../../../website/terms.html"),
        include_str!("../../../website/privacy.html"),
        include_str!("../../../website/404.html"),
    ];
    for page in pages {
        assert!(page.contains("content=\"#14161a\""));
        assert!(page.contains("content=\"#f6f8f6\" media=\"(prefers-color-scheme: light)\""));
        // HTML chooses the first matching theme-color. An unconditional dark
        // tag before the light override masks the light browser colour.
        let colors: Vec<_> = page
            .split('<')
            .filter_map(|tag| tag.split_once('>').map(|(tag, _)| tag))
            .filter(|tag| tag.contains("name=\"theme-color\""))
            .collect();
        for light in [false, true] {
            let selected = colors
                .iter()
                .find(|tag| !tag.contains("media=") || light)
                .unwrap();
            assert!(selected.contains(if light { "#f6f8f6" } else { "#14161a" }));
        }
        assert!(!page.contains("<script"));
        if page.contains("brand-mark") {
            assert!(page.contains("stroke=\"currentColor\""));
        }
    }
    for svg in [
        include_str!("../../../website/favicon.svg"),
        include_str!("../../../website/logo.svg"),
    ] {
        assert!(svg.contains("prefers-color-scheme: light"));
        assert!(svg.contains("currentColor"));
        assert!(!svg.contains("#b6ff76"));
    }
}

#[test]
fn svg_palette_styles_have_exact_csp_authorization() {
    let headers = include_str!("../../../website/_headers");
    assert!(!headers.contains("'unsafe-inline'"));
    assert!(!headers.contains("'unsafe-eval'"));
    assert_eq!(headers.matches("'sha256-").count(), 2);
    for svg in [
        include_str!("../../../website/favicon.svg"),
        include_str!("../../../website/logo.svg"),
    ] {
        assert_eq!(svg.matches("<style>").count(), 1);
        let (_, style) = svg.split_once("<style>").unwrap();
        let (style, _) = style.split_once("</style>").unwrap();
        let hash = STANDARD.encode(Sha256::digest(style.as_bytes()));
        assert!(
            headers.contains(&format!("'sha256-{hash}'")),
            "SVG style must be authorized by its exact bytes"
        );
    }
}

#[test]
fn flat_readable_presentation_limits_motion_and_avoids_remote_fonts() {
    let css = include_str!("../../../website/style.css");
    for declaration in css.split(['{', '}', ';']) {
        let Some((property, value)) = declaration.split_once(':') else {
            continue;
        };
        let property = property.trim().to_ascii_lowercase();
        if property.starts_with("border-left") || property.starts_with("border-inline-start") {
            let compact = value.split_whitespace().collect::<String>();
            assert!(
                !compact.contains("var(--accent"),
                "accent stripe: {declaration}"
            );
        }
    }
    assert!(css.contains(".post-reply { margin-inline-start:"));
    for forbidden in [
        "text-shadow",
        "box-shadow",
        "filter:",
        "backdrop-filter",
        "background-image",
        "mix-blend-mode",
        "text-stroke",
        "@import",
        "@font-face",
        "scanline",
        "flicker",
        "blur(",
    ] {
        assert!(!css.contains(forbidden), "forbidden effect: {forbidden}");
    }
    for selector in ["html::before", "html::after", "body::before", "body::after"] {
        assert!(!css.contains(selector));
    }
    // Only the cursor may repeat indefinitely. Art needs an interaction and motion consent.
    let cursor = "@media (hover: hover) and (prefers-reduced-motion: no-preference) {\n  .brand:hover::after { animation: cursor-blink 1.1s step-end infinite; }\n}";
    let normalized = css.replace("\r\n", "\n");
    assert_eq!(normalized.matches(cursor).count(), 1);
    assert_eq!(css.matches("@keyframes cursor-blink").count(), 1);
    assert_eq!(css.matches("@keyframes terminal-type").count(), 1);
    assert_eq!(css.matches("@keyframes").count(), 6);
    assert_eq!(normalized.matches("infinite").count(), 1);
    let (_, motion) = normalized
        .split_once("@media (prefers-reduced-motion: no-preference) {\n")
        .unwrap();
    let (motion, _) = motion.split_once("\n}").unwrap();
    for name in ["wingbeat", "bob", "blink", "greet"] {
        assert_eq!(css.matches(&format!("@keyframes {name} ")).count(), 1);
        let (selector, _) = motion.split_once(&format!("animation: {name} ")).unwrap();
        let rule = selector.rsplit('}').next().unwrap();
        assert!(rule.contains(":hover") && rule.contains(":focus-within"));
    }
    // Night mode, focus and hover all trigger the same short gestures.
    let trigger = ".island:is(:hover, :focus-within, :has(input:checked)):not(:active)";
    for target in [
        ".wing",
        ":is(.robot-head, .traveler-head)",
        ".sailboat",
        ".eyes",
    ] {
        assert!(motion.contains(&format!("{trigger} {target} {{")));
    }
    assert_eq!(motion.matches("animation: greet ").count(), 2);
    assert!(motion.contains(".wing { transform-origin: 4px 1px; animation: wingbeat "));
    for selector in [".flock", ".gull", ".bird", ".bird-body"] {
        assert!(!motion.contains(&format!("{selector} {{ transform:")));
    }
    assert!(!motion.contains("transition: transform"));
    assert_eq!(
        normalized.matches("transition:").count(),
        motion.matches("transition:").count()
    );
    assert_eq!(
        normalized
            .replace(cursor, "")
            .replace(motion, "")
            .matches("animation:")
            .count(),
        2
    );
    assert!(css.contains("system-ui, -apple-system"));
    assert!(css.contains(".brand, .eyebrow"));
}
