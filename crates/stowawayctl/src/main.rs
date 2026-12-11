//! `stowawayctl`: control a running Stowaway from the command line.

use anyhow::{bail, Context, Result};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use stowaway_core::automation::{Click, Command, Response};
use stowaway_core::config::{socket_path, Config};
use stowaway_core::model::{ItemId, Section};

const USAGE: &str = "\
stowawayctl — control Stowaway, the menu bar manager

USAGE:
  stowawayctl <command> [args]

ITEMS
  list                         Item ids, for use with show/activate
  details                      Items as JSON: id, name, subtitle, bundle id, section
  show <id> [--click left|right|option-left|option-right|none]
  activate <id>                Show an item and click it
  move <id> <shown|hidden|always-hidden> [index]
  arrange                      Rearrange the menu bar to match the saved layout

VISIBILITY
  toggle | toggle-all | show-all | hide
  focus [on|off]               Hide everything but the clock and Control Center
  tray [on|off]                Show hidden items in a floating tray
  search [query]               Open Quick Search

PROFILES
  profiles                     List profiles and the active one
  profile <name>               Apply a profile
  save-profile <name>          Save the current layout as a profile
  delete-profile <name>

SETTINGS
  export [file]                Write the whole configuration (.stowawayconfig)
  import <file>                Merge profiles and triggers from a configuration
  settings                     Open the settings window
  reload                       Re-read the settings file
  reset                        Delete all settings (Stowaway must not be running)
  ping | quit
";

fn main() {
    if let Err(e) = run() {
        eprintln!("stowawayctl: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a = |i: usize| args.get(i).map(String::as_str);
    let need = |i: usize, what: &str| -> Result<String> {
        args.get(i)
            .cloned()
            .with_context(|| format!("missing {what}\n\n{USAGE}"))
    };
    let on_off = |i: usize| -> Result<Option<bool>> {
        Ok(match a(i) {
            None => None,
            Some("on") => Some(true),
            Some("off") => Some(false),
            Some(x) => bail!("expected on or off, got {x:?}"),
        })
    };

    let cmd = match a(0) {
        None | Some("help") | Some("-h") | Some("--help") => {
            return emit(USAGE);
        }
        Some("reset") => return reset(),
        Some("list") => Command::List,
        Some("details") => Command::Details,
        Some("show") => {
            let item = ItemId(need(1, "item id")?);
            let click = match a(2) {
                Some("--click") => {
                    Click::parse(&need(3, "click kind")?).context("bad click kind")?
                }
                None => Click::None,
                Some(x) => bail!("unexpected argument {x:?}"),
            };
            Command::Show { item, click }
        }
        Some("activate") => Command::Activate {
            item: ItemId(need(1, "item id")?),
        },
        Some("move") => Command::SetSection {
            item: ItemId(need(1, "item id")?),
            section: match need(2, "section")?.as_str() {
                "shown" => Section::Shown,
                "hidden" => Section::Hidden,
                "always-hidden" | "always_hidden" => Section::AlwaysHidden,
                x => bail!("unknown section {x:?}"),
            },
            index: a(3)
                .map(str::parse)
                .transpose()
                .context("index must be a number")?,
        },
        Some("arrange") => Command::Arrange,
        Some("toggle") => Command::Toggle,
        Some("toggle-all") => Command::ToggleAlwaysHidden,
        Some("show-all") => Command::ShowAll,
        Some("hide") => Command::Hide,
        Some("focus") => Command::Focus { on: on_off(1)? },
        Some("tray") => Command::Tray { on: on_off(1)? },
        Some("search") => Command::Search {
            query: (args.len() > 1).then(|| args[1..].join(" ")),
        },
        Some("profiles") => Command::Profiles,
        Some("profile") => Command::ApplyProfile {
            name: need(1, "profile name")?,
        },
        Some("save-profile") => Command::SaveProfile {
            name: need(1, "profile name")?,
        },
        Some("delete-profile") => Command::DeleteProfile {
            name: need(1, "profile name")?,
        },
        Some("export") => Command::Export,
        Some("import") => {
            let path = need(1, "file")?;
            let text = std::fs::read_to_string(&path).with_context(|| format!("reading {path}"))?;
            Command::Import {
                config: serde_json::from_str(&text).context("not JSON")?,
            }
        }
        Some("reload") => Command::Reload,
        Some("settings") => Command::Settings,
        Some("ping") => Command::Ping,
        Some("quit") => Command::Quit,
        Some(x) => bail!("unknown command {x:?}\n\n{USAGE}"),
    };

    let export_to = matches!(cmd, Command::Export)
        .then(|| a(1).map(str::to_string))
        .flatten();
    let list = matches!(cmd, Command::List);
    match send(&cmd)? {
        Response::Error { message } => bail!("{message}"),
        Response::Ok { data: None } => {}
        Response::Ok { data: Some(v) } => {
            if let Some(path) = export_to {
                std::fs::write(&path, serde_json::to_vec_pretty(&v)?)?;
                eprintln!("wrote {path}");
            } else if list {
                let mut out = String::new();
                for id in v.as_array().into_iter().flatten() {
                    out.push_str(id.as_str().unwrap_or_default());
                    out.push('\n');
                }
                emit(&out)?;
            } else if let Some(s) = v.as_str() {
                emit(&format!("{s}\n"))?;
            } else {
                emit(&format!("{}\n", serde_json::to_string_pretty(&v)?))?;
            }
        }
    }
    Ok(())
}

/// Writes to stdout. A reader that stops early (`| head`) is not an error.
fn emit(text: &str) -> Result<()> {
    let mut out = std::io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|_| out.flush()) {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        r => Ok(r?),
    }
}

fn send(cmd: &Command) -> Result<Response> {
    let path = socket_path();
    let mut stream = UnixStream::connect(&path).with_context(|| {
        format!(
            "Stowaway doesn't seem to be running (no socket at {})",
            path.display()
        )
    })?;
    let mut line = serde_json::to_string(cmd)?;
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply)?;
    serde_json::from_str(&reply).context("unreadable reply from Stowaway")
}

fn reset() -> Result<()> {
    if UnixStream::connect(socket_path()).is_ok() {
        bail!("quit Stowaway first (stowawayctl quit)");
    }
    let path = stowaway_core::config::config_path();
    if path.exists() {
        let backup = path.with_extension("json.bak");
        std::fs::rename(&path, &backup)?;
        eprintln!("settings moved to {}", backup.display());
    }
    // Forget our status items' saved positions.
    for key in [
        "control",
        "divider.hidden",
        "divider.always",
        "divider.focus",
    ] {
        let _ = std::process::Command::new("/usr/bin/defaults")
            .args([
                "delete",
                "dev.stowaway.Stowaway",
                &format!("NSStatusItem Preferred Position stowaway.{key}"),
            ])
            .output();
    }
    let _ = Config::default();
    Ok(())
}
