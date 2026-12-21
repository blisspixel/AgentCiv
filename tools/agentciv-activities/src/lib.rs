//! Data shared by a host and its readers. No URLs, arguments or commands.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const CAPABILITY: &str = "activities.catalog";
pub const LIMIT: usize = 12;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activity {
    pub id: String,
    pub name: String,
    pub description: String,
    pub launch: Launch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Launch {
    Local,
    Tunnel,
    Tool,
}

impl Launch {
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "local client",
            Self::Tunnel => "separate tunnel",
            Self::Tool => "tool client",
        }
    }
}

pub fn valid(list: &[Activity]) -> bool {
    let mut ids = BTreeSet::new();
    let label = |v: &str, n| {
        !v.trim().is_empty()
            && v.chars().count() <= n
            && v.chars().all(|c| {
                !c.is_control()
                    && !matches!(
                        c,
                        '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                            | '\u{2060}'..='\u{206f}' | '\u{feff}'
                    )
            })
    };
    (1..=LIMIT).contains(&list.len())
        && list.iter().all(|a| {
            (1..=32).contains(&a.id.len())
                && a.id.as_bytes()[0].is_ascii_lowercase()
                && a.id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && ids.insert(&a.id)
                && label(&a.name, 56)
                && label(&a.description, 240)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_labels_and_unique_selectors() {
        let item = Activity {
            id: "game-2".into(),
            name: "Clock garden".into(),
            description: "A shared puzzle".into(),
            launch: Launch::Local,
        };
        assert!(valid(std::slice::from_ref(&item)));
        assert!(!valid(&[]));
        assert!(!valid(&[item.clone(), item.clone()]));
        for id in ["", "1", "-test", "../path", "Hello", "a b", &"a".repeat(33)] {
            assert!(!valid(&[Activity {
                id: id.into(),
                ..item.clone()
            }]));
        }
        for name in [" ", "\x1b[1m", "a\u{202e}b", &"x".repeat(57)] {
            assert!(!valid(&[Activity {
                name: name.into(),
                ..item.clone()
            }]));
        }
        assert!(!valid(&[Activity {
            description: "x".repeat(241),
            ..item.clone()
        }]));
        for kind in [Launch::Local, Launch::Tool, Launch::Tunnel] {
            assert!(!kind.label().is_empty())
        }
    }
}
