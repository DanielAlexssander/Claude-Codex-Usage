//! Descobre a conversa de cada Codex aberto. O processo não diz qual é: ela é achada nos registros
//! de `CODEX_HOME/sessions`, pela pasta e pela hora em que foram escritos. Só a primeira linha de
//! cada registro (os metadados) é lida.

use crate::sessions::{Provider, TerminalSession};
use serde_json::Value;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// A primeira linha traz as instruções da sessão e pode ser grande.
const MAX_FIRST_LINE: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversation {
    pub id: String,
    /// ms epoch
    pub modified: i64,
}

#[derive(Clone, Debug)]
struct Meta {
    id: String,
    cwd: String,
}

/// Metadados já lidos; `None`: não é uma conversa do usuário num terminal.
#[derive(Default)]
pub struct Rollouts {
    known: HashMap<PathBuf, Option<Meta>>,
}

struct Rollout {
    home: PathBuf,
    meta: Meta,
    modified: i64,
}

impl Rollouts {
    /// Conversa de cada pid do Codex. Entre sessões da mesma pasta e conta, qual fica com qual não
    /// importa: as mesmas conversas são reabertas nos mesmos lugares.
    pub fn conversations(&mut self, sessions: &[TerminalSession]) -> HashMap<u32, Conversation> {
        let codex: Vec<&TerminalSession> = sessions.iter().filter(|s| s.provider == Provider::Codex).collect();
        let Some(oldest) = codex.iter().map(|s| s.started_at.unwrap_or(0)).min() else {
            self.known.clear();
            return HashMap::new();
        };
        let homes: HashSet<PathBuf> = codex.iter().filter_map(|s| home_of(s)).collect();
        let rollouts: Vec<Rollout> = homes.iter().flat_map(|home| self.recent(home, oldest)).collect();
        assign(&codex, &rollouts)
    }

    fn recent(&mut self, home: &Path, since: i64) -> Vec<Rollout> {
        walkdir::WalkDir::new(home.join("sessions"))
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_file() && e.path().extension().is_some_and(|x| x == "jsonl"))
            .filter_map(|entry| {
                let modified = entry.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
                let modified = i64::try_from(modified.as_millis()).ok().filter(|&m| m >= since)?;
                let meta = self.known.entry(entry.path().to_path_buf()).or_insert_with(|| read_meta(entry.path()));
                Some(Rollout { home: home.to_path_buf(), meta: meta.clone()?, modified })
            })
            .collect()
    }
}

fn home_of(session: &TerminalSession) -> Option<PathBuf> {
    session.resume.codex_home.clone().or_else(|| dirs::home_dir().map(|h| h.join(".codex")))
}

fn read_meta(path: &Path) -> Option<Meta> {
    let mut line = String::new();
    BufReader::new(std::fs::File::open(path).ok()?.take(MAX_FIRST_LINE)).read_line(&mut line).ok()?;
    parse_meta(&line)
}

/// Ficam de fora os subagentes (a origem é um objeto) e o aplicativo do Codex.
fn parse_meta(line: &str) -> Option<Meta> {
    let value: Value = serde_json::from_str(line).ok()?;
    let payload = &value["payload"];
    if value["type"] != "session_meta" || payload["source"].is_object() || payload["originator"] == "Codex Desktop" {
        return None;
    }
    Some(Meta { id: payload["id"].as_str()?.into(), cwd: payload["cwd"].as_str()?.into() })
}

/// Caminho comparável: o Windows não diferencia maiúsculas nem o tipo de barra.
fn normalized(path: &str) -> String {
    let path = path.trim_start_matches(r"\\?\").replace('\\', "/");
    let path = path.trim_end_matches('/');
    if cfg!(windows) { path.to_lowercase() } else { path.to_string() }
}

fn assign(sessions: &[&TerminalSession], rollouts: &[Rollout]) -> HashMap<u32, Conversation> {
    // `codex resume <id>` diz qual é a conversa: os outros não ficam com ela
    let reserved: HashMap<&str, u32> =
        sessions.iter().filter_map(|s| Some((s.resume.session_id.as_deref()?, s.pid))).collect();
    let mut ordered = sessions.to_vec();
    // o que abriu por último tem menos opções: escolhe primeiro
    ordered.sort_by_key(|s| Reverse(s.started_at));
    let mut taken: HashSet<&str> = HashSet::new();
    let mut found = HashMap::new();
    for session in ordered {
        let (home, cwd) = (home_of(session), normalized(&session.cwd));
        let best = rollouts
            .iter()
            .filter(|r| {
                let id = r.meta.id.as_str();
                Some(&r.home) == home.as_ref()
                    && normalized(&r.meta.cwd) == cwd
                    && r.modified >= session.started_at.unwrap_or(0)
                    && !taken.contains(id)
                    && reserved.get(id).is_none_or(|&pid| pid == session.pid)
            })
            .max_by_key(|r| r.modified);
        if let Some(rollout) = best {
            taken.insert(&rollout.meta.id);
            found.insert(session.pid, Conversation { id: rollout.meta.id.clone(), modified: rollout.modified });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::{Resume, TerminalState};

    fn session(pid: u32, started: i64, home: &str, resumed: Option<&str>) -> TerminalSession {
        TerminalSession {
            pid,
            provider: Provider::Codex,
            account: None,
            project: "app".into(),
            cwd: "/dev/App/".into(),
            root: String::new(),
            title: None,
            state: TerminalState::Idle,
            state_since: None,
            answered_at: None,
            starting: false,
            started_at: Some(started),
            activity: None,
            screen: None,
            host: None,
            has_window: true,
            resume: Resume { session_id: resumed.map(Into::into), codex_home: Some(home.into()), ..Resume::default() },
        }
    }

    fn rollout(id: &str, home: &str, cwd: &str, modified: i64) -> Rollout {
        Rollout { home: home.into(), meta: Meta { id: id.into(), cwd: cwd.into() }, modified }
    }

    fn id_of(found: &HashMap<u32, Conversation>, pid: u32) -> Option<&str> {
        found.get(&pid).map(|c| c.id.as_str())
    }

    #[test]
    fn each_codex_gets_its_own_conversation() {
        let (a, b) = (session(1, 100, "/h", None), session(2, 200, "/h", None));
        let rollouts = [
            rollout("antiga", "/h", "/dev/App", 90), // de antes dos dois
            rollout("a", "/h", "/dev/App", 150),
            rollout("b", "/h", "/dev/App", 250),
            rollout("outra-conta", "/h2", "/dev/App", 300),
            rollout("outra-pasta", "/h", "/dev/outro", 300),
        ];
        let found = assign(&[&a, &b], &rollouts);
        assert_eq!((id_of(&found, 1), id_of(&found, 2)), (Some("a"), Some("b")));
    }

    #[test]
    fn a_resumed_conversation_is_not_given_to_another_terminal() {
        let (a, b) = (session(1, 100, "/h", Some("r")), session(2, 200, "/h", None));
        let found = assign(&[&a, &b], &[rollout("r", "/h", "/dev/App", 300)]);
        assert_eq!((id_of(&found, 1), id_of(&found, 2)), (Some("r"), None));
    }

    #[test]
    fn only_conversations_of_a_terminal_count() {
        let line = |source: &str, originator: &str| {
            format!(r#"{{"type":"session_meta","payload":{{"id":"x","cwd":"/a","source":{source},"originator":"{originator}"}}}}"#)
        };
        assert_eq!(parse_meta(&line(r#""vscode""#, "codex-tui")).map(|m| m.id).as_deref(), Some("x"));
        assert!(parse_meta(&line(r#"{"subagent":{}}"#, "codex-tui")).is_none());
        assert!(parse_meta(&line(r#""vscode""#, "Codex Desktop")).is_none());
        assert!(parse_meta("lixo").is_none());
    }
}
