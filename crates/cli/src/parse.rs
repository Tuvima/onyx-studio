//! Reads what was typed after `onyx`. Hand-written on purpose: the command set is small and this keeps the
//! tool free of an extra library.

/// One thing to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Status,
    ModelsList,
    ModelsDownload {
        id: String,
        pack: Option<String>,
    },
    ModelsDelete {
        id: String,
        yes: bool,
    },
    ModelsUse {
        id: String,
    },
    Chat {
        text: String,
    },
    Start,
    Stop,
    Bench {
        name: String,
    },
    DevicesList,
    DevicesRemove {
        id: String,
    },
    /// `onyx devices manage <id> on|off`: "Can manage this PC" (only possible here, on the PC itself).
    DevicesManage {
        id: String,
        on: bool,
    },
    UpdateCheck,
    UpdateApply,
    Pair,
    Help,
    Version,
}

/// The command and whether the answer should be JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub json: bool,
    pub command: Command,
}

/// A usage mistake, in plain words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError(pub String);

impl std::fmt::Display for UsageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn usage(msg: impl Into<String>) -> UsageError {
    UsageError(format!("{} Try: onyx help", msg.into()))
}

pub const HELP: &str = "onyx: manage Onyx Studio from a terminal

  onyx status                       Is the AI running, and which model
  onyx start | stop                 Start or stop the AI
  onyx models list                  The models on this PC
  onyx models download <id> [--pack <file>]
  onyx models delete <id> [--yes]   Delete a downloaded model
  onyx models use <id>              Start the AI with this model
  onyx chat \"question\"              Ask the AI (the answer streams in)
  onyx bench --name <your name>     Measure speed (stops the AI for a while)
  onyx devices list                 Paired phones and computers
  onyx devices remove <id>
  onyx devices manage <id> on|off   Let a device manage this PC (off by default)
  onyx update check | apply         Look for, or install, a newer Basalt
  onyx pair                         Show a pairing code, fingerprint and QR code

Add --json to any command for machine-readable output.
Onyx Studio (or onyx-studio --server) has to be running for most commands.";

/// Reads the words after `onyx`.
pub fn parse(args: &[String]) -> Result<Parsed, UsageError> {
    let mut json = false;
    let mut yes = false;
    let mut pack: Option<String> = None;
    let mut name: Option<String> = None;
    let mut words: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--json" => json = true,
            "--yes" | "-y" => yes = true,
            "--help" | "-h" => words.insert(0, "help"),
            "--version" | "-V" => words.insert(0, "version"),
            "--pack" | "--name" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or_else(|| usage(format!("{a} needs a value.")))?;
                if a == "--pack" {
                    pack = Some(v.clone());
                } else {
                    name = Some(v.clone());
                }
            }
            s if s.starts_with("--") => return Err(usage(format!("I don't know the option {s}."))),
            s => words.push(s),
        }
        i += 1;
    }
    let need = |what: &str, w: Option<&&str>| -> Result<String, UsageError> {
        w.map(|s| s.to_string())
            .ok_or_else(|| usage(format!("Which {what}?")))
    };
    let extra = |max: usize| -> Result<(), UsageError> {
        if words.len() > max {
            Err(usage(format!(
                "Too many words after \"{}\".",
                words[..max].join(" ")
            )))
        } else {
            Ok(())
        }
    };
    let command = match words.as_slice() {
        [] | ["help", ..] => Command::Help,
        ["version", ..] => Command::Version,
        ["status"] => Command::Status,
        ["start"] => Command::Start,
        ["stop"] => Command::Stop,
        ["pair"] => Command::Pair,
        ["bench"] => Command::Bench {
            name: name.ok_or_else(|| {
                usage("Tell me who is sharing the result: onyx bench --name <your name>.")
            })?,
        },
        ["models", rest @ ..] => match rest.first().copied() {
            Some("list") => {
                extra(2)?;
                Command::ModelsList
            }
            Some("download") => {
                extra(3)?;
                Command::ModelsDownload {
                    id: need("model", rest.get(1))?,
                    pack,
                }
            }
            Some("delete") => {
                extra(3)?;
                Command::ModelsDelete {
                    id: need("model", rest.get(1))?,
                    yes,
                }
            }
            Some("use") => {
                extra(3)?;
                Command::ModelsUse {
                    id: need("model", rest.get(1))?,
                }
            }
            _ => return Err(usage("Use onyx models list, download, delete or use.")),
        },
        ["devices", rest @ ..] => match rest.first().copied() {
            Some("list") => {
                extra(2)?;
                Command::DevicesList
            }
            Some("remove") => {
                extra(3)?;
                Command::DevicesRemove {
                    id: need("device", rest.get(1))?,
                }
            }
            Some("manage") => {
                extra(4)?;
                let id = need("device", rest.get(1))?;
                let on = match rest.get(2).copied() {
                    Some("on") => true,
                    Some("off") => false,
                    _ => return Err(usage("Say on or off: onyx devices manage <id> on.")),
                };
                Command::DevicesManage { id, on }
            }
            _ => return Err(usage("Use onyx devices list, remove or manage.")),
        },
        ["update", rest @ ..] => match rest.first().copied() {
            Some("check") => {
                extra(2)?;
                Command::UpdateCheck
            }
            Some("apply") => {
                extra(2)?;
                Command::UpdateApply
            }
            _ => return Err(usage("Use onyx update check or apply.")),
        },
        ["chat", rest @ ..] => {
            let text = rest.join(" ");
            if text.trim().is_empty() {
                return Err(usage(
                    "What do you want to ask? onyx chat \"your question\".",
                ));
            }
            Command::Chat { text }
        }
        [other, ..] => return Err(usage(format!("I don't know \"{other}\"."))),
    };
    Ok(Parsed { json, command })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Parsed, UsageError> {
        let args: Vec<String> = shell_words(s);
        parse(&args)
    }

    fn shell_words(s: &str) -> Vec<String> {
        // a tiny splitter that understands double quotes, enough for the tests
        let (mut out, mut cur, mut q) = (Vec::new(), String::new(), false);
        for c in s.chars() {
            match c {
                '"' => q = !q,
                ' ' if !q => {
                    if !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                    }
                }
                c => cur.push(c),
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        out
    }

    #[test]
    fn every_command_parses() {
        let cases: Vec<(&str, Command)> = vec![
            ("status", Command::Status),
            ("start", Command::Start),
            ("stop", Command::Stop),
            ("pair", Command::Pair),
            ("models list", Command::ModelsList),
            (
                "models download m1",
                Command::ModelsDownload {
                    id: "m1".into(),
                    pack: None,
                },
            ),
            (
                "models download m1 --pack a.gguf",
                Command::ModelsDownload {
                    id: "m1".into(),
                    pack: Some("a.gguf".into()),
                },
            ),
            (
                "models delete m1",
                Command::ModelsDelete {
                    id: "m1".into(),
                    yes: false,
                },
            ),
            (
                "models delete m1 --yes",
                Command::ModelsDelete {
                    id: "m1".into(),
                    yes: true,
                },
            ),
            ("models use m1", Command::ModelsUse { id: "m1".into() }),
            (
                "chat \"what is 2 plus 2\"",
                Command::Chat {
                    text: "what is 2 plus 2".into(),
                },
            ),
            (
                "chat hello there",
                Command::Chat {
                    text: "hello there".into(),
                },
            ),
            ("bench --name Shy", Command::Bench { name: "Shy".into() }),
            ("devices list", Command::DevicesList),
            (
                "devices remove d1",
                Command::DevicesRemove { id: "d1".into() },
            ),
            (
                "devices manage d1 on",
                Command::DevicesManage {
                    id: "d1".into(),
                    on: true,
                },
            ),
            (
                "devices manage d1 off",
                Command::DevicesManage {
                    id: "d1".into(),
                    on: false,
                },
            ),
            ("update check", Command::UpdateCheck),
            ("update apply", Command::UpdateApply),
            ("help", Command::Help),
            ("", Command::Help),
            ("--version", Command::Version),
        ];
        for (text, want) in cases {
            let got = p(text).unwrap_or_else(|e| panic!("{text}: {e}"));
            assert_eq!(got.command, want, "{text}");
            assert!(!got.json);
        }
    }

    #[test]
    fn json_works_anywhere_on_every_command() {
        for text in [
            "--json status",
            "status --json",
            "models --json list",
            "devices list --json",
            "update check --json",
            "pair --json",
        ] {
            assert!(p(text).unwrap().json, "{text}");
        }
        assert!(!p("status").unwrap().json);
    }

    #[test]
    fn mistakes_get_a_plain_message() {
        for bad in [
            "frobnicate",
            "models",
            "models download",
            "models list extra",
            "devices manage d1",
            "devices manage d1 maybe",
            "devices remove",
            "update",
            "bench",
            "chat",
            "status --colour",
            "models download m1 --pack",
        ] {
            let e = p(bad).unwrap_err();
            assert!(e.0.contains("onyx help"), "{bad}: {e}");
        }
    }
}
