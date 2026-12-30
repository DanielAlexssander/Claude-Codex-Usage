//! Salvar, fechar e reabrir os conjuntos de terminais (ver `saves`). Quem fecha e quem abre vem de fora,
//! para a ordem das coisas poder ser testada sem terminais de verdade.

use super::codex::Rollouts;
use super::saves::{self, SaveSet, Shelf};
use super::store::{Saved, Store};
use super::{describe, now_ms, saved_sessions, LostTerminal, Noted, Recovery};
use crate::sessions::{self, Provider, TerminalSession, TerminalState, Terminals, GONE};
use crate::{closing, diag_log};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use sysinfo::System;
use tauri::{AppHandle, Emitter, Manager};

/// Evento com a lista de salvos.
const SAVED_EVENT: &str = "saved-terminals";
pub(super) const BUSY: &str = "Espere a operação anterior terminar.";
const NOTHING: &str = "Nenhum terminal para salvar.";
const NOT_FOUND: &str = "Esse salvo não existe mais.";
const NOT_IN_SET: &str = "Esse terminal não está mais no salvo.";
const UNSEEN: &str = "não deu para ver se a IA está trabalhando";
const STARTED: &str = "começou a trabalhar";

/// Um conjunto salvo, para a interface.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedSet {
    pub id: String,
    pub name: Option<String>,
    pub saved_at: i64,
    pub automatic: bool,
    pub terminals: Vec<LostTerminal>,
}

impl From<&SaveSet> for SavedSet {
    fn from(set: &SaveSet) -> Self {
        SavedSet {
            id: set.id.clone(),
            name: set.name.clone(),
            saved_at: set.saved_at,
            automatic: set.automatic,
            terminals: set.terminals.iter().map(LostTerminal::from).collect(),
        }
    }
}

/// Terminal que ficou aberto ou fora do salvo, e por quê.
#[derive(Serialize, Debug)]
pub struct KeptTerminal {
    pub project: String,
    pub reason: String,
}

#[derive(Serialize, Debug)]
pub struct SaveResult {
    /// `None`: nada foi salvo nem fechado (ver `busy`)
    pub saved: Option<SavedSet>,
    pub busy: Vec<String>,
    pub closed: usize,
    pub kept: Vec<KeptTerminal>,
    /// projetos que entraram com a conversa mais provável, sem certeza de que é a deles
    pub unsure: Vec<String>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ReopenedSet {
    pub opened: usize,
    pub already_open: usize,
    pub failures: Vec<String>,
}

type Described = Vec<(TerminalSession, Noted)>;

struct Stored {
    set: SaveSet,
    /// pid e projeto de quem pode ser fechado
    closable: Vec<(u32, String)>,
    /// quem entrou no salvo e não pode ser fechado
    held: Vec<KeptTerminal>,
    /// quem não entrou no salvo
    left_out: Vec<KeptTerminal>,
    unsure: Vec<String>,
}

/// Grava um salvo com os que podem ser salvos.
fn store_set(shelf: &Shelf, described: Described, name: Option<String>) -> Result<Stored, String> {
    let open = described.len();
    let (mut terminals, mut closable, mut held) = (Vec::new(), Vec::new(), Vec::new());
    let (mut left_out, mut unsure) = (Vec::new(), Vec::new());
    for (session, noted) in described {
        let project = session.project;
        match noted {
            Noted::Sure(terminal) => {
                terminals.push(terminal);
                closable.push((session.pid, project));
            }
            Noted::Doubtful(terminal, reason) => {
                // sem conversa, abre um terminal novo: não há o que conferir
                if terminal.session.is_some() && !session.starting {
                    unsure.push(project.clone());
                }
                terminals.push(terminal);
                held.push(KeptTerminal { project, reason });
            }
            Noted::Refused(reason) => left_out.push(KeptTerminal { project, reason }),
        }
    }
    let reasons: Vec<&str> = left_out.iter().map(|k| k.reason.as_str()).collect();
    diag_log(&format!("salvar terminais: {} de {open} no salvo; de fora: {reasons:?}", terminals.len()));
    if terminals.is_empty() {
        return Err(NOTHING.into());
    }
    let set = SaveSet::new(name, now_ms(), false, terminals);
    shelf.change(|saves| saves.with(set.clone()))?;
    Ok(Stored { set, closable, held, left_out, unsure })
}

pub(super) fn save(shelf: &Shelf, described: Described, name: Option<String>) -> Result<SaveResult, String> {
    let Stored { set, left_out, unsure, .. } = store_set(shelf, described, name)?;
    Ok(SaveResult { saved: Some(SavedSet::from(&set)), busy: Vec::new(), closed: 0, kept: left_out, unsure })
}

/// Projetos das IAs que trabalham ou esperam resposta.
fn busy_projects(described: &Described) -> Vec<String> {
    let busy = |s: &TerminalSession| {
        !s.starting && matches!(s.state, TerminalState::Working | TerminalState::Waiting)
    };
    described.iter().filter(|(s, _)| busy(s)).map(|(s, _)| s.project.clone()).collect()
}

/// Quem não dá para ver se está trabalhando. Não entra nas ocupadas: esperar por ele poderia não acabar.
fn unseen(described: &Described) -> HashSet<u32> {
    let hidden = |s: &TerminalSession| !s.starting && s.state == TerminalState::Unknown;
    described.iter().filter(|(s, _)| hidden(s)).map(|(s, _)| s.pid).collect()
}

/// Por que um terminal não é fechado sem `force`, pelo que se vê dele agora.
fn blocker(state: Option<TerminalState>) -> Option<&'static str> {
    match state {
        Some(TerminalState::Working | TerminalState::Waiting) => Some(STARTED),
        Some(TerminalState::Unknown) => Some(UNSEEN),
        // parado; ou já fora da lista, e quem fecha diz que saiu
        Some(TerminalState::Idle | TerminalState::Limited) | None => None,
    }
}

/// Grava o salvo e só então fecha os que entraram nele. Sem `force`, só os que se vê que estão parados,
/// olhando cada um de novo na hora de fechar.
pub(super) fn save_and_close(
    shelf: &Shelf,
    described: Described,
    name: Option<String>,
    force: bool,
    mut look: impl FnMut(u32) -> Option<TerminalState>,
    mut close: impl FnMut(u32) -> Result<(), String>,
) -> Result<SaveResult, String> {
    let busy = busy_projects(&described);
    if !force && !busy.is_empty() {
        return Ok(SaveResult { saved: None, busy, closed: 0, kept: Vec::new(), unsure: Vec::new() });
    }
    let left_open = if force { HashSet::new() } else { unseen(&described) };
    let Stored { set, closable, held, left_out, unsure } = store_set(shelf, described, name)?;
    let mut kept: Vec<KeptTerminal> = held.into_iter().chain(left_out).collect();
    let mut closed = 0;
    for (pid, project) in closable {
        let held = if left_open.contains(&pid) {
            Some(UNSEEN)
        } else {
            (!force).then(|| blocker(look(pid))).flatten()
        };
        let outcome = held.map_or_else(|| close(pid), |reason| Err(reason.to_string()));
        match outcome {
            Ok(()) => closed += 1,
            // saiu no meio-tempo
            Err(e) if e == GONE => closed += 1,
            Err(reason) => {
                diag_log(&format!("salvar e fechar, terminal {pid}: {reason}"));
                kept.push(KeptTerminal { project, reason });
            }
        }
    }
    Ok(SaveResult { saved: Some(SavedSet::from(&set)), busy: Vec::new(), closed, kept, unsure })
}

/// O terminal da posição `at`, se falta. Os outros gastam antes o que já está aberto: de dois iguais com um
/// aberto, o que se pede é o que falta.
fn missing_one(terminals: &[Saved], at: usize, open: &[Saved]) -> Result<Vec<Saved>, String> {
    let wanted = terminals.get(at).ok_or(NOT_IN_SET)?;
    let others = terminals.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, s)| s);
    let ordered: Vec<Saved> = others.chain([wanted]).cloned().collect();
    let taken = saves::already_open(&ordered, open).pop() == Some(true);
    Ok(if taken { Vec::new() } else { vec![wanted.clone()] })
}

/// Abre o que falta do salvo (ou só o da posição `index`). O salvo não muda.
pub(super) fn reopen_set(
    set: &SaveSet,
    index: Option<usize>,
    open: &[Saved],
    mut open_one: impl FnMut(&Saved) -> Result<(), String>,
) -> Result<ReopenedSet, String> {
    let (wanted, missing) = match index {
        None => (set.terminals.len(), saves::missing(&set.terminals, open)),
        Some(at) => (1, missing_one(&set.terminals, at, open)?),
    };
    let mut result = ReopenedSet { opened: 0, already_open: wanted - missing.len(), failures: Vec::new() };
    for saved in &missing {
        match open_one(saved) {
            Ok(()) => result.opened += 1,
            Err(e) => result.failures.push(e),
        }
    }
    Ok(result)
}

/// Sessão do Claude em que nada foi pedido não tem conversa: reabre como terminal novo, com outro id.
/// Para saber se ela já está aberta vale então a pasta.
pub(super) fn resumable(saved: Saved, recorded: fn(&Saved) -> bool) -> Saved {
    let empty = saved.provider == Provider::Claude && !recorded(&saved);
    Saved { session: saved.session.filter(|_| !empty), ..saved }
}

/// O que estava aberto quando o computador reiniciou (ou o logon mudou).
pub(super) struct Restart {
    /// o logon atual
    logon: String,
    open: Vec<Saved>,
    /// a hora da última anotação
    saved_at: i64,
}

impl Restart {
    pub(super) fn of(loaded: &Store, logon: &str, terminals_file: &Path) -> Option<Self> {
        if loaded.logon == logon || loaded.open.is_empty() {
            return None;
        }
        let modified = std::fs::metadata(terminals_file).and_then(|m| m.modified()).ok();
        let saved_at = modified.map_or_else(now_ms, |at| chrono::DateTime::<chrono::Utc>::from(at).timestamp_millis());
        Some(Restart { logon: logon.into(), open: loaded.open.clone(), saved_at })
    }
}

/// Uma operação que fecha ou abre terminais por vez; solta mesmo com erro ou pânico.
#[derive(Debug)]
pub(super) struct Operation<'a>(&'a AtomicBool);

impl Drop for Operation<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// `GONE` pode ser só a última lista lida, esquecida quando a janela dos terminais é fechada no meio: lê de
/// novo antes de concluir que o terminal saiu.
pub(super) fn confirming_gone(
    mut end: impl FnMut() -> Result<(), String>,
    read_again: impl FnOnce(),
) -> Result<(), String> {
    match end() {
        Err(e) if e == GONE => {
            read_again();
            end()
        }
        result => result,
    }
}

/// Encerra o terminal `pid`.
fn close(terminals: &Terminals, pid: u32) -> Result<(), String> {
    let read_again = || {
        terminals.read(false);
    };
    confirming_gone(|| closing::end(terminals, pid), read_again)
}

impl Recovery {
    pub(super) fn begin(&self) -> Result<Operation<'_>, String> {
        if self.operating.swap(true, Ordering::AcqRel) {
            return Err(BUSY.into());
        }
        Ok(Operation(&self.operating))
    }

    /// Salvando, fechando ou reabrindo terminais agora?
    pub fn is_operating(&self) -> bool {
        self.operating.load(Ordering::Acquire)
    }

    pub fn saved_sets(&self) -> Result<Vec<SavedSet>, String> {
        Ok(self.shelf.all()?.list.iter().map(SavedSet::from).collect())
    }

    /// Transforma em salvo o que estava aberto antes do reinício; `true` se a lista mudou. Fica para quando o
    /// app começa de fato: uma segunda abertura, que para antes disso, não grava nada.
    pub(super) fn keep_automatic(&self) -> bool {
        let mut pending = self.restart.lock().unwrap();
        let Some(restart) = pending.as_ref() else { return false };
        let terminals = restart.open.iter().map(|s| resumable(s.clone(), self.transcripts)).collect();
        let set = SaveSet::new(None, restart.saved_at, true, terminals);
        // a falha já foi registrada: continua pendente
        let Ok(changed) = self.shelf.change(|saves| saves.after_restart(&restart.logon, set)) else { return false };
        *pending = None;
        changed
    }

    /// Conversas que continuaram com outro id passam a valer nos salvos; `true` se algo mudou.
    pub(super) fn follow(&self, sessions: &[TerminalSession]) -> bool {
        let replaced: Vec<(String, String)> = sessions
            .iter()
            .filter_map(|s| Some((s.resume.replaces.clone()?, s.resume.session_id.clone()?)))
            .collect();
        // a falha já foi registrada; a próxima anotação tenta de novo
        self.shelf.change(|saves| saves.following(&replaced)).unwrap_or(false)
    }

    /// Salva os terminais abertos. Bloqueia.
    pub fn save_now(&self, terminals: &Terminals, name: Option<String>) -> Result<SaveResult, String> {
        self.save_described(describe(terminals.read(false), &mut Rollouts::default()), name)
    }

    pub(super) fn save_described(&self, described: Described, name: Option<String>) -> Result<SaveResult, String> {
        save(&self.shelf, self.without_empty(described), name)
    }

    /// Um Claude em que nada foi pedido é guardado sem conversa (ver `resumable`).
    fn without_empty(&self, described: Described) -> Described {
        let emptied = |session: &TerminalSession, saved| {
            // passou para segundo plano com outro id: já tinha conversa, mesmo que o registro novo ainda não exista
            if session.resume.replaces.is_some() { saved } else { resumable(saved, self.transcripts) }
        };
        described
            .into_iter()
            .map(|(session, noted)| {
                let noted = match noted {
                    Noted::Sure(saved) => Noted::Sure(emptied(&session, saved)),
                    Noted::Doubtful(saved, reason) => Noted::Doubtful(emptied(&session, saved), reason),
                    refused @ Noted::Refused(_) => refused,
                };
                (session, noted)
            })
            .collect()
    }

    /// Salva os terminais abertos e encerra os que entraram no salvo. Bloqueia.
    pub fn save_and_close_all(
        &self,
        terminals: &Terminals,
        name: Option<String>,
        force: bool,
    ) -> Result<SaveResult, String> {
        let _operation = self.begin()?;
        let described = describe(terminals.read(false), &mut Rollouts::default());
        let still_open = || saved_sessions(sessions::open_sessions(&mut System::new()), &mut Rollouts::default());
        let look = |pid| terminals.read(false).into_iter().find(|s| s.pid == pid).map(|s| s.state);
        self.close_and_note(described, name, force, look, |pid| close(terminals, pid), still_open)
    }

    /// Salva, fecha e anota o que continuou aberto.
    pub(super) fn close_and_note(
        &self,
        described: Described,
        name: Option<String>,
        force: bool,
        look: impl FnMut(u32) -> Option<TerminalState>,
        mut close: impl FnMut(u32) -> Result<(), String>,
        still_open: impl FnOnce() -> Vec<Saved>,
    ) -> Result<SaveResult, String> {
        let described = self.without_empty(described);
        let sure = |(session, noted): &(TerminalSession, Noted)| match noted {
            Noted::Sure(saved) => Some((session.pid, saved.clone())),
            Noted::Doubtful(..) | Noted::Refused(_) => None,
        };
        let noted: HashMap<u32, Saved> = described.iter().filter_map(sure).collect();
        let mut closed = Vec::new();
        let close_noting = |pid| {
            let outcome = close(pid);
            if !matches!(&outcome, Err(e) if e != GONE) {
                closed.extend(noted.get(&pid).cloned());
            }
            outcome
        };
        let result = save_and_close(&self.shelf, described, name, force, look, close_noting)?;
        self.forget(&closed);
        if result.saved.is_some() {
            // anota já: desligando logo em seguida, o que foi fechado não pode voltar como perdido
            self.observe(still_open());
        }
        Ok(result)
    }

    pub(super) fn existing(&self, id: &str) -> Result<SaveSet, String> {
        self.shelf.all()?.find(id).cloned().ok_or_else(|| NOT_FOUND.into())
    }

    pub fn rename_saved(&self, id: &str, name: Option<String>) -> Result<(), String> {
        self.existing(id)?;
        self.shelf.change(|saves| saves.renamed(id, name)).map(|_| ())
    }

    pub fn delete_saved(&self, id: &str) -> Result<(), String> {
        self.existing(id)?;
        self.shelf.change(|saves| saves.without(id)).map(|_| ())
    }
}

/// Avisa a interface da lista de salvos.
pub fn emit_saved(app: &AppHandle) {
    // sem conseguir ler (já registrado), a interface fica com a lista que tem
    if let Ok(sets) = app.state::<Recovery>().saved_sets() {
        let _ = app.emit(SAVED_EVENT, sets);
    }
}
