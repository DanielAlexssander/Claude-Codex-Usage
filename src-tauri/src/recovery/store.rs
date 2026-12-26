//! A lista guardada: o que está aberto agora e o que se perdeu no último desligamento.

use crate::sessions::Provider;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Um terminal reaberto que não apareceu na lista neste prazo foi fechado ou não abriu.
const REOPEN_GRACE_MS: i64 = 120_000;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub provider: Provider,
    /// 1 a 3 nas contas extras do Codex; 0 na principal e no Claude
    #[serde(default)]
    pub profile: usize,
    pub cwd: String,
    /// conversa a continuar
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub chrome: bool,
    #[serde(default)]
    pub code_mode: bool,
    #[serde(default)]
    pub title: Option<String>,
    /// ms epoch
    #[serde(default)]
    pub last_activity: Option<i64>,
    /// quando o app mandou abrir de novo (só nos perdidos)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reopened_at: Option<i64>,
}

impl Saved {
    /// O mesmo terminal: a mesma conversa ou, sem conversa, a mesma CLI na mesma pasta.
    pub(super) fn is_same(&self, other: &Saved) -> bool {
        let place = |s: &Saved| (s.provider, s.profile, s.cwd.clone());
        match (&self.session, &other.session) {
            (Some(a), Some(b)) => a == b,
            _ => place(self) == place(other),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Store {
    /// logon em que `open` foi anotado
    pub logon: String,
    /// o usuário saiu do app: o que estava aberto pode ter sido fechado depois, sem o app ver
    pub clean_exit: bool,
    pub open: Vec<Saved>,
    pub lost: Vec<Saved>,
}

pub(super) fn backup(path: &Path) -> PathBuf {
    path.with_extension("json.bak")
}

/// Por que um arquivo guardado não pôde ser usado.
#[derive(Debug)]
pub(super) enum ReadError {
    Missing,
    /// existe, mas a leitura falhou agora: pode estar inteiro
    Unreadable(std::io::Error),
    /// foi lido, mas o conteúdo não presta
    Broken(serde_json::Error),
}

pub(super) fn parse_file<T: DeserializeOwned>(file: &Path) -> Result<T, ReadError> {
    let bytes = std::fs::read(file).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => ReadError::Missing,
        _ => ReadError::Unreadable(e),
    })?;
    serde_json::from_slice(&bytes).map_err(ReadError::Broken)
}

/// Grava por inteiro no disco antes de trocar o arquivo: a luz pode cair a qualquer momento.
pub(super) fn write_json<T: Serialize>(value: &T, path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let new = path.with_extension("json.novo");
    let mut file = std::fs::File::create(&new)?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    file.sync_all()?;
    drop(file);
    match std::fs::rename(path, backup(path)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::fs::rename(new, path)
}

impl Store {
    /// Arquivo ausente ou estragado pela queda de luz: vale a cópia anterior.
    pub fn load(path: &Path) -> Self {
        parse_file(path).or_else(|_| parse_file(&backup(path))).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        write_json(self, path)
    }

    /// No início do app. Em outro logon, o que estava aberto passa a perdido; `true` se foi uma
    /// interrupção (e não uma saída pedida pelo usuário).
    pub fn resume_in(self, logon: &str) -> (Self, bool) {
        if self.logon == logon {
            return (Store { clean_exit: false, ..self }, false);
        }
        // os perdidos de antes continuam: a luz pode ter caído de novo no meio da reabertura
        let mut lost: Vec<Saved> = Vec::new();
        for saved in self.open.into_iter().chain(self.lost) {
            // duas sessões sem conversa na mesma pasta são dois terminais
            let repeated = saved.session.is_some() && lost.iter().any(|s| s.session == saved.session);
            if !repeated {
                lost.push(Saved { reopened_at: None, ..saved });
            }
        }
        let interrupted = !self.clean_exit && !lost.is_empty();
        (Store { logon: logon.into(), clean_exit: false, open: Vec::new(), lost }, interrupted)
    }

    /// Com o que está aberto agora. Perdido que voltou (ou não voltou no prazo) sai da lista.
    pub fn observe(&self, open: Vec<Saved>, now: i64) -> Self {
        let expired = |s: &Saved| s.reopened_at.is_some_and(|at| now - at > REOPEN_GRACE_MS);
        let lost = self.lost.iter().filter(|s| !expired(s) && !open.iter().any(|o| o.is_same(s))).cloned().collect();
        Store { open, lost, ..self.clone() }
    }

    /// Se vale gravar: mudou algo além da hora da última atividade.
    pub fn differs_from(&self, other: &Self) -> bool {
        let still = |list: &[Saved]| list.iter().map(|s| Saved { last_activity: None, ..s.clone() }).collect::<Vec<_>>();
        const ACTIVITY_STEP_MS: i64 = 60_000;
        let moved = |s: &Store| s.open.iter().filter_map(|o| o.last_activity).max().unwrap_or(0) / ACTIVITY_STEP_MS;
        still(&self.open) != still(&other.open) || still(&self.lost) != still(&other.lost) || moved(self) != moved(other)
    }

    /// Perdidos que ainda não foram reabertos.
    pub fn waiting(&self) -> impl Iterator<Item = &Saved> {
        self.lost.iter().filter(|s| s.reopened_at.is_none())
    }

    /// Ordem de reabertura: o de atividade mais recente por último, na frente dos outros.
    pub fn queue(&self) -> Vec<Saved> {
        let mut queue: Vec<Saved> = self.waiting().cloned().collect();
        queue.sort_by_key(|s| s.last_activity);
        queue
    }

    pub fn mark_reopened(&self, saved: &Saved, now: i64) -> Self {
        let mut lost = self.lost.clone();
        // só um: podem existir dois iguais sem conversa
        if let Some(found) = lost.iter_mut().find(|s| *s == saved) {
            found.reopened_at = Some(now);
        }
        Store { lost, ..self.clone() }
    }

    /// Sem um perdido (só um: podem existir dois iguais sem conversa).
    pub fn without_one(&self, saved: &Saved) -> Self {
        let mut lost = self.lost.clone();
        if let Some(at) = lost.iter().position(|s| s == saved) {
            lost.remove(at);
        }
        Store { lost, ..self.clone() }
    }

    pub fn without_lost(&self) -> Self {
        Store { lost: Vec::new(), ..self.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(session: &str, last_activity: i64) -> Saved {
        Saved {
            provider: Provider::Claude,
            profile: 0,
            cwd: "/dev/app".into(),
            session: (!session.is_empty()).then(|| session.into()),
            chrome: false,
            code_mode: false,
            title: None,
            last_activity: Some(last_activity),
            reopened_at: None,
        }
    }

    fn ids(list: &[Saved]) -> Vec<&str> {
        list.iter().map(|s| s.session.as_deref().unwrap_or("-")).collect()
    }

    fn store(open: Vec<Saved>) -> Store {
        Store { logon: "a".into(), open, ..Store::default() }
    }

    #[test]
    fn restarting_the_app_loses_nothing_and_a_new_logon_loses_all() {
        let before = store(vec![saved("1", 10), saved("2", 20)]);
        let (same, interrupted) = before.clone().resume_in("a");
        assert_eq!((same, interrupted), (before.clone(), false));

        let (after, interrupted) = before.resume_in("b");
        assert!(interrupted);
        assert_eq!((ids(&after.lost), after.open.len(), after.logon.as_str()), (vec!["1", "2"], 0, "b"));
    }

    #[test]
    fn after_a_requested_exit_it_only_offers() {
        let (after, interrupted) = Store { clean_exit: true, ..store(vec![saved("1", 1)]) }.resume_in("b");
        assert!(!interrupted);
        assert_eq!(ids(&after.lost), ["1"]);
        assert!(!store(vec![]).resume_in("b").1, "nada aberto, nada a reabrir");
    }

    #[test]
    fn a_second_power_loss_in_the_middle_keeps_the_ones_that_did_not_return() {
        let (first, _) = store(vec![saved("1", 1), saved("2", 2), saved("3", 3)]).resume_in("b");
        let first = first.mark_reopened(&saved("1", 1), 100).mark_reopened(&saved("2", 2), 100);
        // só a primeira chegou a aparecer; a luz cai de novo antes da terceira
        let (second, interrupted) = first.observe(vec![saved("1", 1)], 200).resume_in("c");
        assert!(interrupted);
        assert_eq!(ids(&second.lost), ["1", "2", "3"]);
    }

    #[test]
    fn returned_and_expired_terminals_leave_the_list() {
        let (lost, _) = store(vec![saved("1", 1), saved("2", 2), saved("3", 3)]).resume_in("b");
        let marked = lost.mark_reopened(&saved("2", 2), 1_000);
        assert_eq!(marked.waiting().count(), 2);
        let next = marked.observe(vec![saved("1", 9)], 2_000);
        assert_eq!(ids(&next.lost), ["2", "3"]);
        let next = next.observe(vec![], 1_000 + REOPEN_GRACE_MS + 1);
        assert_eq!(ids(&next.lost), ["3"], "o usuário ainda não decidiu sobre a 3");
    }

    #[test]
    fn the_most_recent_opens_last() {
        let (lost, _) = store(vec![saved("novo", 30), saved("velho", 10), saved("meio", 20)]).resume_in("b");
        assert_eq!(ids(&lost.queue()), ["velho", "meio", "novo"]);
    }

    #[test]
    fn two_terminals_without_a_conversation_are_two() {
        let (lost, _) = store(vec![saved("", 1), saved("", 1)]).resume_in("b");
        assert_eq!(lost.lost.len(), 2);
        assert_eq!(lost.mark_reopened(&saved("", 1), 5).waiting().count(), 1);
    }

    #[test]
    fn only_relevant_changes_are_written() {
        let base = store(vec![saved("1", 60_000)]);
        assert!(!store(vec![saved("1", 61_000)]).differs_from(&base));
        assert!(store(vec![saved("1", 180_000)]).differs_from(&base));
        assert!(store(vec![saved("2", 60_000)]).differs_from(&base));
    }

    #[test]
    fn a_file_broken_by_the_power_loss_falls_back_to_the_previous_one() {
        let dir = std::env::temp_dir().join(format!("ccu-lista-{}", std::process::id()));
        let path = dir.join("terminais.json");
        let (first, second) = (store(vec![saved("1", 1)]), store(vec![saved("2", 2)]));
        first.save(&path).unwrap();
        second.save(&path).unwrap();
        assert_eq!(Store::load(&path), second);
        std::fs::write(&path, vec![0u8; 300]).unwrap();
        assert_eq!(Store::load(&path), first);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(Store::load(&path), Store::default());
    }
}
