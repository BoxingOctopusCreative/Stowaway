//! Commands accepted from the CLI (JSON lines over a Unix socket) and from
//! `stowaway://` URLs.

use crate::model::{ItemId, MenuItem, Section};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Click {
    #[default]
    Left,
    Right,
    OptionLeft,
    OptionRight,
    /// Reveal without clicking.
    None,
}

impl Click {
    pub fn parse(s: &str) -> Option<Click> {
        Some(match s {
            "left" | "" => Click::Left,
            "right" => Click::Right,
            "option-left" | "optionleft" => Click::OptionLeft,
            "option-right" | "optionright" => Click::OptionRight,
            "none" | "show" => Click::None,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "cmd")]
pub enum Command {
    Ping,
    /// Ids only.
    List,
    /// Full item details.
    Details,
    Toggle,
    ToggleAlwaysHidden,
    ShowAll,
    Hide,
    /// Reveal an item, optionally click it.
    Show {
        item: ItemId,
        #[serde(default)]
        click: Click,
    },
    /// Reveal and left-click an item.
    Activate {
        item: ItemId,
    },
    Search {
        #[serde(default)]
        query: Option<String>,
    },
    Focus {
        #[serde(default)]
        on: Option<bool>,
    },
    ApplyProfile {
        name: String,
    },
    SaveProfile {
        name: String,
    },
    DeleteProfile {
        name: String,
    },
    Profiles,
    /// Moves an item to a section in the authored layout and the menu bar.
    SetSection {
        item: ItemId,
        section: Section,
        #[serde(default)]
        index: Option<usize>,
    },
    /// Arrange the menu bar to match the authored layout.
    Arrange,
    Tray {
        #[serde(default)]
        on: Option<bool>,
    },
    Reload,
    /// Opens the settings window.
    Settings,
    Export,
    Import {
        config: serde_json::Value,
    },
    /// Replaces the whole configuration, as the settings window does. Rejected
    /// with every problem listed if it doesn't validate.
    SetConfig {
        config: serde_json::Value,
    },
    Quit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemDetails {
    #[serde(flatten)]
    pub item: MenuItem,
    pub section: Section,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum Response {
    Ok {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        data: Option<serde_json::Value>,
    },
    Error {
        message: String,
    },
}

impl Response {
    pub fn ok() -> Self {
        Response::Ok { data: None }
    }
    pub fn data(v: impl Serialize) -> Self {
        match serde_json::to_value(v) {
            Ok(v) => Response::Ok { data: Some(v) },
            Err(e) => Response::err(e),
        }
    }
    pub fn err(e: impl std::fmt::Display) -> Self {
        Response::Error {
            message: e.to_string(),
        }
    }
}

/// Parses `stowaway://verb?key=value&…`.
pub fn parse_url(url: &str) -> Result<Command, String> {
    let rest = url
        .strip_prefix("stowaway://")
        .ok_or("not a stowaway:// URL")?;
    let (verb, query) = rest.split_once('?').unwrap_or((rest, ""));
    let verb = verb.trim_end_matches('/');
    let params: Vec<(String, String)> = query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (percent_decode(k), percent_decode(v))
        })
        .collect();
    let get = |k: &str| {
        params
            .iter()
            .find(|(pk, _)| pk == k)
            .map(|(_, v)| v.clone())
    };
    let need = |k: &str| get(k).ok_or_else(|| format!("missing `{k}` parameter"));
    let flag = |k: &str| get(k).map(|v| matches!(v.as_str(), "1" | "true" | "on" | "yes"));
    Ok(match verb {
        "toggle" => Command::Toggle,
        "toggle-always-hidden" => Command::ToggleAlwaysHidden,
        "showall" | "show-all" => Command::ShowAll,
        "hide" => Command::Hide,
        "show" => Command::Show {
            item: ItemId(need("item")?),
            click: Click::parse(&get("click").unwrap_or_default()).ok_or("bad `click` value")?,
        },
        "activate" => Command::Activate {
            item: ItemId(need("item")?),
        },
        "search" => Command::Search {
            query: get("query"),
        },
        "focus" => Command::Focus { on: flag("on") },
        "profile" => Command::ApplyProfile {
            name: need("name")?,
        },
        "tray" => Command::Tray { on: flag("on") },
        "arrange" => Command::Arrange,
        "reload" => Command::Reload,
        "settings" | "preferences" => Command::Settings,
        other => return Err(format!("unknown command `{other}`")),
    })
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
                {
                    Ok(v) => {
                        out.push(v);
                        i += 3;
                        continue;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(parse_url("stowaway://toggle").unwrap(), Command::Toggle);
        assert_eq!(
            parse_url("stowaway://show?item=com.a%2FWi%20Fi&click=right").unwrap(),
            Command::Show {
                item: ItemId("com.a/Wi Fi".into()),
                click: Click::Right
            }
        );
        assert_eq!(
            parse_url("stowaway://focus?on=1").unwrap(),
            Command::Focus { on: Some(true) }
        );
        assert!(parse_url("stowaway://show").is_err());
        assert!(parse_url("http://x").is_err());
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn command_json() {
        let c: Command = serde_json::from_str(r#"{"cmd":"activate","item":"com.x/y"}"#).unwrap();
        assert_eq!(
            c,
            Command::Activate {
                item: ItemId("com.x/y".into())
            }
        );
        let s = serde_json::to_string(&Response::ok()).unwrap();
        assert_eq!(s, r#"{"status":"ok"}"#);
    }
}
