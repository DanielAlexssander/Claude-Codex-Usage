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

#[derive(Clone)]
struct Rollout {
    home: PathBuf,
    meta: Meta,
    modified: i64,
}

impl Rollouts {
    /// Conversa de cada pid do Codex. Entre sessões da mesma pasta e conta, qual fica com qual não
    /// importa: as mesmas conversas são reabertas nos mesmos lugares.
    pub fn conversations(&mut self, sessions: &[TerminalSession]) -> HashMap<u32, Conversation> {
        let (codex, rollouts) = self.of_open(sessions);
        assign(&codex, &rollouts)
    }

    /// Só as conversas de que se tem certeza, para poder fechar o terminal (ver `certain`).
    pub fn certain_conversations(&mut self, sessions: &[TerminalSession]) -> HashMap<u32, Conversation> {
        let (codex, rollouts) = self.of_open(sessions);
        certain(&codex, &rollouts)
    }

    /// Os Codex abertos e os registros escritos desde que o primeiro deles começou.
    fn of_open<'a>(&mut self, sessions: &'a [TerminalSession]) -> (Vec<&'a TerminalSession>, Vec<Rollout>) {
        let codex: Vec<&TerminalSession> = sessions.iter().filter(|s| s.provider == Provider::Codex).collect();
        let Some(oldest) = codex.iter().map(|s| s.started_at.unwrap_or(0)).min() else {
            self.known.clear();
            return (codex, Vec::new());
        };
        let homes: HashSet<PathBuf> = codex.iter().filter_map(|s| home_of(s)).collect();
        let rollouts = homes.iter().flat_map(|home| self.recent(home, oldest)).collect();
        (codex, rollouts)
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

/// Para fechar um terminal é preciso ter certeza da conversa dele. A conta é feita por pasta e conta do Codex.
fn certain(sessions: &[&TerminalSession], rollouts: &[Rollout]) -> HashMap<u32, Conversation> {
    // o que alguém recebeu em `resume <id>` não é candidato de outro terminal
    let told: HashSet<&str> = sessions.iter().filter_map(|s| s.resume.session_id.as_deref()).collect();
    let mut places: HashMap<(Option<PathBuf>, String), Vec<&TerminalSession>> = HashMap::new();
    for &session in sessions {
        places.entry((home_of(session), normalized(&session.cwd))).or_default().push(session);
    }
    let in_place = |(home, cwd): &(Option<PathBuf>, String)| -> Vec<Rollout> {
        let here = |r: &&Rollout| Some(&r.home) == home.as_ref() && normalized(&r.meta.cwd) == *cwd;
        rollouts.iter().filter(here).cloned().collect()
    };
    places.iter().flat_map(|(place, open)| certain_in(open, &in_place(place), &told)).collect()
}

/// Os terminais de uma pasta. Candidatas são as conversas escritas desde que eles começaram e as ditas em
/// `resume`: havendo mais candidatas que terminais, alguma foi aberta e fechada, ou um terminal trocou de
/// conversa, e nenhum é certo. O mesmo se um sem `resume` ficar sem conversa (um pode estar com a do outro).
fn certain_in(open: &[&TerminalSession], rollouts: &[Rollout], told: &HashSet<&str>) -> HashMap<u32, Conversation> {
    let started = |s: &TerminalSession| s.started_at.unwrap_or(0);
    let since = open.iter().map(|s| started(s)).min().unwrap_or(0);
    let untold = |r: &&Rollout| r.modified >= since && !told.contains(r.meta.id.as_str());
    let others: Vec<Rollout> = rollouts.iter().filter(untold).cloned().collect();
    let (resumed, fresh): (Vec<&TerminalSession>, Vec<&TerminalSession>) =
        open.iter().copied().partition(|s| s.resume.session_id.is_some());
    let resumed_ids: HashSet<&str> = resumed.iter().filter_map(|s| s.resume.session_id.as_deref()).collect();
    let other_ids: HashSet<&str> = others.iter().map(|r| r.meta.id.as_str()).collect();
    if resumed_ids.len() + other_ids.len() > open.len() {
        return HashMap::new();
    }
    let mut found = assign(&fresh, &others);
    if found.len() < fresh.len() {
        found.clear();
    }
    // `resume` só vale se nenhuma conversa sem dono puder ser deste terminal
    let owned: HashSet<String> = found.values().map(|c| c.id.clone()).collect();
    let orphan = |s: &TerminalSession| others.iter().any(|r| r.modified >= started(s) && !owned.contains(&r.meta.id));
    let sure = resumed.iter().filter(|s| !orphan(s));
    found.extend(sure.filter_map(|s| Some((s.pid, resumed_conversation(s, rollouts)?))));
    found
}

/// A conversa dos args, nunca a de outro registro.
fn resumed_conversation(session: &TerminalSession, rollouts: &[Rollout]) -> Option<Conversation> {
    let id = session.resume.session_id.clone()?;
    let written = rollouts.iter().filter(|r| r.meta.id == id).map(|r| r.modified).max();
    let modified = written.or(session.resume.last_activity).or(session.started_at).unwrap_or(0);
    Some(Conversation { id, modified })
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
            resets_at: None,
            continues: false,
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

    /// Um `CODEX_HOME` de mentira com um registro por conversa, todas em `/dev/App`.
    fn home_with(name: &str, ids: &[&str]) -> PathBuf {
        let home = std::env::temp_dir().join(format!("ccu-codex-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("sessions")).unwrap();
        for id in ids {
            let payload = serde_json::json!({ "id": id, "cwd": "/dev/App", "source": "cli", "originator": "codex-tui" });
            let line = serde_json::json!({ "type": "session_meta", "payload": payload });
            std::fs::write(home.join("sessions").join(format!("{id}.jsonl")), format!("{line}\n")).unwrap();
        }
        home
    }

    /// O que iria para o salvo de cada terminal aberto `(começou, resume)`, com esses registros na pasta.
    /// Só os que podem ser fechados; `None` nos que ficam em dúvida.
    fn saved_ids(name: &str, open: &[(i64, Option<&str>)], written: &[&str]) -> Vec<Option<String>> {
        let home = home_with(name, written);
        let sessions = open.iter().zip(1..).map(|(&(started, resumed), pid)| {
            session(pid, started, home.to_str().unwrap(), resumed)
        });
        let noted = crate::recovery::describe(sessions.collect(), &mut Rollouts::default());
        std::fs::remove_dir_all(&home).unwrap();
        noted.into_iter().map(|(_, n)| if let crate::recovery::Noted::Sure(s) = n { s.session } else { None }).collect()
    }

    fn some(ids: &[&str]) -> Vec<Option<String>> {
        ids.iter().map(|id| Some(id.to_string())).collect()
    }

    #[test]
    fn one_open_and_another_closed_later_leaves_the_open_one_unidentified() {
        assert_eq!(saved_ids("fechado", &[(1, None)], &["a", "b"]), [None]);
        assert_eq!(saved_ids("fechado-resume", &[(1, Some("a"))], &["a", "b"]), [None]);
        // o que foi dito em `resume` conta mesmo sem registro novo
        assert_eq!(saved_ids("fechado-parado", &[(1, Some("r"))], &["x"]), [None]);
    }

    #[test]
    fn one_open_with_a_single_candidate_is_identified() {
        assert_eq!(saved_ids("um", &[(1, None)], &["a"]), some(&["a"]));
        assert_eq!(saved_ids("um-resume", &[(1, Some("a"))], &["a"]), some(&["a"]));
        assert_eq!(saved_ids("um-parado", &[(1, Some("r"))], &[]), some(&["r"]));
    }

    #[test]
    fn two_open_with_two_candidates_are_both_identified() {
        let mut found = saved_ids("dois", &[(1, None), (2, None)], &["a", "b"]);
        found.sort();
        assert_eq!(found, some(&["a", "b"]));
        // o de `resume` fica com o id dos args, nunca com outro registro
        assert_eq!(saved_ids("dois-resume", &[(2, Some("r")), (1, None)], &["r", "b"]), some(&["r", "b"]));
    }

    #[test]
    fn a_resumed_one_is_doubtful_while_a_candidate_has_no_owner() {
        // o segundo começou depois do registro: "x" só pode ser do que veio com `resume`
        let later = i64::MAX;
        assert_eq!(saved_ids("sem-dono", &[(1, Some("r")), (later, None)], &["x"]), [None, None]);
        assert_eq!(saved_ids("com-dono", &[(1, Some("r")), (later, None)], &["r"]), [Some("r".into()), None]);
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
