//! Abrir de novo os perdidos e os salvos, sem abrir em dobro. Quem abre vem de fora, para dar para testar
//! sem terminais de verdade.

use super::actions::{reopen_set, resumable, ReopenedSet};
use super::codex::Rollouts;
use super::saves::{already_open, missing, SaveSet};
use super::store::{Saved, Store};
use super::{launch, now_ms, open_now, LostTerminal, Recovery, Reopened, STAGGER};
use crate::sessions::{self, Provider};
use crate::terminal;
use std::time::{Duration, Instant};
use sysinfo::System;

/// Por quanto tempo o que o app acabou de abrir conta como aberto, mesmo sem aparecer na lista.
const RECENT: Duration = Duration::from_secs(20);

/// O que o app abriu há pouco, só na memória: o processo pode ainda não existir, e um Claude vazio pode
/// estar iniciando.
#[derive(Clone, Default)]
pub(super) struct Recent(Vec<(Saved, Instant)>);

impl Recent {
    fn with(&self, saved: Saved, now: Instant) -> Self {
        let kept = self.0.iter().filter(|(_, at)| now.duration_since(*at) < RECENT).cloned();
        Recent(kept.chain([(saved, now)]).collect())
    }

    /// Sem um que foi fechado (só um: podem existir dois iguais sem conversa).
    fn without(&self, closed: &Saved) -> Self {
        let mut list = self.0.clone();
        if let Some(at) = list.iter().position(|(saved, _)| same_opening(saved, closed)) {
            list.remove(at);
        }
        Recent(list)
    }

    fn alive(&self, now: Instant) -> Vec<Saved> {
        let alive = self.0.iter().filter(|(_, at)| now.duration_since(*at) < RECENT);
        alive.map(|(saved, _)| saved.clone()).collect()
    }
}

/// A mesma conversa ou, os dois sem conversa, a mesma CLI na mesma pasta.
fn same_opening(a: &Saved, b: &Saved) -> bool {
    a.session == b.session && a.is_same(b)
}

/// Abre um de cada vez, com `STAGGER` entre eles.
fn opener() -> impl FnMut(&Saved) -> Result<(), String> {
    let mut first = true;
    move |saved| {
        if !std::mem::replace(&mut first, false) {
            std::thread::sleep(STAGGER);
        }
        terminal::reopen(&launch(saved))
    }
}

impl Recovery {
    /// Reabre os perdidos, do mais parado para o mais recente (que abre por último). Bloqueia.
    pub(super) fn reopen_all(&self) -> Reopened {
        let _operation = match self.begin() {
            Ok(operation) => operation,
            Err(busy) => return Reopened { failures: vec![busy], ..Reopened::default() },
        };
        let open = open_now(sessions::open_sessions(&mut System::new()), &mut Rollouts::default());
        self.reopen_lost(&open, opener())
    }

    /// Quem já está aberto não abre de novo e sai da lista de perdidos.
    pub(super) fn reopen_lost(&self, open: &[Saved], mut open_one: impl FnMut(&Saved) -> Result<(), String>) -> Reopened {
        let mut result = Reopened::default();
        for (lost, compared, already) in self.lost_queue(open) {
            if already {
                self.change_lost(|store| store.without_one(&lost));
                continue;
            }
            // antes de abrir: se a luz cair de novo no meio, os que ainda não voltaram continuam na lista
            self.change_lost(|store| store.mark_reopened(&lost, now_ms()));
            match open_one(&lost) {
                Ok(()) => {
                    self.remember(compared);
                    result.opened += 1;
                }
                Err(e) => result.failures.push(e),
            }
        }
        result
    }

    /// Os perdidos que esperam, na ordem de reabertura: cada um como é comparado e se já está aberto.
    fn lost_queue(&self, open: &[Saved]) -> Vec<(Saved, Saved, bool)> {
        let (queue, marked) = {
            let store = self.store.lock().unwrap();
            let marked: Vec<Saved> = store.lost.iter().filter(|s| s.reopened_at.is_some()).cloned().collect();
            (store.queue(), marked)
        };
        // os já marcados gastam antes o terminal aberto que é deles
        let compared: Vec<Saved> =
            marked.iter().chain(&queue).map(|s| resumable(s.clone(), self.transcripts)).collect();
        let taken = already_open(&compared, &self.with_recent(open));
        let waiting = compared.into_iter().zip(taken).skip(marked.len());
        queue.into_iter().zip(waiting).map(|(lost, (compared, taken))| (lost, compared, taken)).collect()
    }

    /// Reabre o que falta de um salvo (ou um terminal dele). Bloqueia.
    pub fn reopen_saved(&self, id: &str, index: Option<usize>) -> Result<ReopenedSet, String> {
        let _operation = self.begin()?;
        let sessions = sessions::open_sessions(&mut System::new());
        self.follow(&sessions);
        let set = self.existing(id)?;
        let open = open_now(sessions, &mut Rollouts::default());
        self.reopen_chosen(&set, index, &open, opener())
    }

    pub(super) fn reopen_chosen(
        &self,
        set: &SaveSet,
        index: Option<usize>,
        open: &[Saved],
        mut open_one: impl FnMut(&Saved) -> Result<(), String>,
    ) -> Result<ReopenedSet, String> {
        reopen_set(set, index, &self.with_recent(open), |saved| {
            self.check_record(saved)?;
            // como no "Reabrir todos", marcado antes de abrir: um caminho não repete o outro
            self.mark_lost(saved);
            open_one(saved)?;
            self.remember(saved.clone());
            Ok(())
        })
    }

    /// O Claude apaga conversas antigas: sem o registro, abriria um terminal vazio no lugar.
    fn check_record(&self, saved: &Saved) -> Result<(), String> {
        if saved.provider == Provider::Claude && saved.session.is_some() && !(self.transcripts)(saved) {
            let project = LostTerminal::from(saved).project;
            return Err(format!("A conversa de {project} não existe mais: o Claude apaga as antigas."));
        }
        Ok(())
    }

    /// Marca como reaberto o perdido que é este terminal, se houver.
    fn mark_lost(&self, saved: &Saved) {
        let waiting: Vec<Saved> = self.store.lock().unwrap().waiting().cloned().collect();
        let same = |lost: &Saved| same_opening(&resumable(lost.clone(), self.transcripts), saved);
        if let Some(lost) = waiting.into_iter().find(same) {
            self.change_lost(|store| store.mark_reopened(&lost, now_ms()));
        }
    }

    fn change_lost(&self, edit: impl FnOnce(&Store) -> Store) {
        let mut store = self.store.lock().unwrap();
        *store = edit(&store);
        self.save(&store);
    }

    /// O que está aberto, mais o que o app acabou de abrir e ainda não apareceu.
    fn with_recent(&self, open: &[Saved]) -> Vec<Saved> {
        let recent = self.recent.lock().unwrap().alive(Instant::now());
        open.iter().cloned().chain(missing(&recent, open)).collect()
    }

    fn remember(&self, saved: Saved) {
        let mut recent = self.recent.lock().unwrap();
        *recent = recent.with(saved, Instant::now());
    }

    /// O que o próprio app fechou pode ser reaberto na hora.
    pub(super) fn forget(&self, closed: &[Saved]) {
        let mut recent = self.recent.lock().unwrap();
        *recent = closed.iter().fold(recent.clone(), |left, saved| left.without(saved));
    }
}

#[cfg(test)]
mod tests;
