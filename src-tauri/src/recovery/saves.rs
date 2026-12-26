//! O histórico de salvos (`salvos.json`): conjuntos de terminais que podem ser reabertos quantas vezes se
//! quiser. Guarda só o que `Saved` guarda, nunca o que está na tela.

use super::store::{self, ReadError, Saved};
use crate::diag_log;
use crate::sessions::Provider;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

pub const SAVES_FILE: &str = "salvos.json";
/// Os da versão de desenvolvimento, à parte: "salvar e fechar" precisa gravar também nela.
pub const DEV_SAVES_FILE: &str = "salvos.dev.json";
/// Quantos salvos criados sozinhos ficam; os do usuário só saem quando ele apaga.
pub const MAX_AUTOMATIC: usize = 10;
/// Tamanho do nome, em caracteres.
const MAX_NAME: usize = 60;
const NOT_WRITTEN: &str = "Não foi possível gravar os terminais salvos.";
const NOT_READ: &str = "Não foi possível ler os terminais salvos. Tente de novo.";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SaveSet {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    /// ms epoch
    pub saved_at: i64,
    /// criado sozinho depois de um reinício
    #[serde(default)]
    pub automatic: bool,
    pub terminals: Vec<Saved>,
}

impl SaveSet {
    pub fn new(name: Option<String>, saved_at: i64, automatic: bool, terminals: Vec<Saved>) -> Self {
        // dois salvos no mesmo milissegundo não podem ter o mesmo id
        static SEQUENCE: AtomicU32 = AtomicU32::new(0);
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let id = format!("{:x}-{sequence:x}", chrono::Utc::now().timestamp_millis());
        SaveSet { id, name: clean_name(name), saved_at, automatic, terminals }
    }

    /// As conversas do conjunto (sem conversa, a pasta), para saber se dois têm as mesmas.
    fn conversations(&self) -> Vec<(bool, usize, bool, &str)> {
        fn key(s: &Saved) -> (bool, usize, bool, &str) {
            let codex = s.provider == Provider::Codex;
            (codex, s.profile, s.session.is_some(), s.session.as_deref().unwrap_or(&s.cwd))
        }
        let mut keys: Vec<_> = self.terminals.iter().map(key).collect();
        keys.sort_unstable();
        keys
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Saves {
    /// o mais novo primeiro
    pub list: Vec<SaveSet>,
    /// logon cujo salvo automático já foi criado: apagado pelo usuário, não volta
    pub auto_logon: String,
}

impl Saves {
    /// Com mais um conjunto. Um automático com as mesmas conversas substitui o anterior (reinícios
    /// seguidos não enchem a lista).
    pub fn with(&self, set: SaveSet) -> Self {
        if set.terminals.is_empty() {
            return self.clone();
        }
        let repeats = |old: &SaveSet| set.automatic && old.automatic && old.conversations() == set.conversations();
        // o nome que o usuário deu ao anterior continua
        let name = set.name.clone().or_else(|| self.list.iter().find(|s| repeats(s)).and_then(|s| s.name.clone()));
        let older = self.list.iter().filter(|s| !repeats(s)).cloned();
        let mut list: Vec<SaveSet> = std::iter::once(SaveSet { name, ..set.clone() }).chain(older).collect();
        list.sort_by_key(|s| Reverse(s.saved_at));
        let mut unnamed = 0;
        list.retain(|s| {
            // o automático que o usuário nomeou não conta nem sai
            let disposable = s.automatic && s.name.is_none();
            unnamed += usize::from(disposable);
            !disposable || unnamed <= MAX_AUTOMATIC
        });
        Saves { list, auto_logon: self.auto_logon.clone() }
    }

    /// Com o salvo automático do logon `logon`, criado uma vez só.
    pub fn after_restart(&self, logon: &str, set: SaveSet) -> Self {
        if self.auto_logon == logon || set.terminals.is_empty() {
            return self.clone();
        }
        Saves { auto_logon: logon.into(), ..self.with(set) }
    }

    pub fn find(&self, id: &str) -> Option<&SaveSet> {
        self.list.iter().find(|s| s.id == id)
    }

    pub fn renamed(&self, id: &str, name: Option<String>) -> Self {
        let name = clean_name(name);
        self.mapped(|s| if s.id == id { SaveSet { name: name.clone(), ..s.clone() } } else { s.clone() })
    }

    pub fn without(&self, id: &str) -> Self {
        let list = self.list.iter().filter(|s| s.id != id).cloned().collect();
        Saves { list, auto_logon: self.auto_logon.clone() }
    }

    /// Conversas do Claude que continuaram com outro id (`(anterior, novo)`), em todos os salvos.
    pub fn following(&self, replaced: &[(String, String)]) -> Self {
        let follow = |saved: &Saved| {
            let claude = saved.provider == Provider::Claude;
            let found = replaced.iter().find(|(old, _)| claude && saved.session.as_ref() == Some(old));
            let session = found.map(|(_, new)| new.clone()).or_else(|| saved.session.clone());
            Saved { session, ..saved.clone() }
        };
        self.mapped(|s| SaveSet { terminals: s.terminals.iter().map(follow).collect(), ..s.clone() })
    }

    fn mapped(&self, change: impl Fn(&SaveSet) -> SaveSet) -> Self {
        Saves { list: self.list.iter().map(change).collect(), auto_logon: self.auto_logon.clone() }
    }
}

/// Nome digitado pelo usuário: sem controles, sem espaço nas pontas e curto; vazio é sem nome.
pub fn clean_name(name: Option<String>) -> Option<String> {
    let visible: String = name?.chars().filter(|c| !c.is_control()).collect();
    let cut: String = visible.trim().chars().take(MAX_NAME).collect();
    let name = cut.trim_end();
    (!name.is_empty()).then(|| name.to_string())
}

/// Os salvos que não estão abertos, na ordem de reabertura (o de atividade mais recente por último).
pub fn missing(saved: &[Saved], open: &[Saved]) -> Vec<Saved> {
    let taken = already_open(saved, open);
    let left = saved.iter().zip(taken).filter(|(_, taken)| !taken);
    let mut missing: Vec<Saved> = left.map(|(s, _)| s.clone()).collect();
    missing.sort_by_key(|s| s.last_activity);
    missing
}

/// Para cada salvo, se ele já está aberto. Cada terminal aberto conta para um salvo só; entre iguais, o que
/// vem antes. Sem conversa no salvo, vale a pasta; com conversa, um terminal não identificado na mesma pasta
/// não conta: ela é aberta.
pub fn already_open(saved: &[Saved], open: &[Saved]) -> Vec<bool> {
    let mut free: Vec<&Saved> = open.iter().collect();
    let mut taken = vec![false; saved.len()];
    // primeiro as mesmas conversas: um sem conversa não pode ficar com o par de outro
    let exact = |a: &Saved, b: &Saved| a.session.is_some() && a.session == b.session;
    let place = |a: &Saved, b: &Saved| a.session.is_none() && a.is_same(b);
    claim(saved, &mut free, &mut taken, exact);
    claim(saved, &mut free, &mut taken, place);
    taken
}

/// Marca os salvos que acham par em `free`; cada par encontrado sai de lá.
fn claim(saved: &[Saved], free: &mut Vec<&Saved>, taken: &mut [bool], same: impl Fn(&Saved, &Saved) -> bool) {
    for (wanted, taken) in saved.iter().zip(taken).filter(|(_, taken)| !**taken) {
        if let Some(at) = free.iter().position(|open| same(wanted, open)) {
            free.swap_remove(at);
            *taken = true;
        }
    }
}

/// Os salvos em memória e no disco.
pub struct Shelf {
    path: PathBuf,
    /// `None`: o arquivo ainda não pôde ser lido, e nada é gravado por cima dele
    saves: Mutex<Option<Saves>>,
}

impl Shelf {
    /// Só lê: nada é gravado nem mudado de lugar antes da primeira alteração.
    pub fn open(path: PathBuf) -> Self {
        // a falha já foi registrada; a leitura é tentada de novo quando precisar
        let saves = Mutex::new(read_saves(&path).ok());
        Shelf { path, saves }
    }

    pub fn all(&self) -> Result<Saves, String> {
        let mut cache = self.saves.lock().unwrap();
        self.loaded(&mut cache).map(|saves| saves.clone())
    }

    fn loaded<'a>(&self, cache: &'a mut Option<Saves>) -> Result<&'a mut Saves, String> {
        let saves = match cache.take() {
            Some(saves) => saves,
            None => read_saves(&self.path)?,
        };
        Ok(cache.insert(saves))
    }

    /// Lê, altera e grava de uma vez. `Ok(true)` se mudou; se a gravação falhar, nada muda.
    pub fn change(&self, edit: impl FnOnce(&Saves) -> Saves) -> Result<bool, String> {
        let mut cache = self.saves.lock().unwrap();
        let saves = self.loaded(&mut cache)?;
        let next = edit(saves);
        if next == *saves {
            return Ok(false);
        }
        let written = set_aside_broken(&self.path).and_then(|()| store::write_json(&next, &self.path));
        written.map_err(|e| {
            diag_log(&format!("terminais salvos, gravação: {e}"));
            NOT_WRITTEN.to_string()
        })?;
        *saves = next;
        Ok(true)
    }
}

/// O arquivo ou, se ele faltar ou não prestar, a cópia. `Err`: há um arquivo que não deu para ler agora, e
/// usar outra coisa no lugar dele poderia perder salvos.
fn read_saves(path: &Path) -> Result<Saves, String> {
    let failed = |e: std::io::Error| {
        diag_log(&format!("terminais salvos, leitura: {e}"));
        NOT_READ.to_string()
    };
    match store::parse_file(path) {
        Ok(saves) => return Ok(saves),
        Err(ReadError::Unreadable(e)) => return Err(failed(e)),
        Err(ReadError::Broken(e)) => diag_log(&format!("terminais salvos, arquivo ilegível: {e}")),
        Err(ReadError::Missing) => {}
    }
    match store::parse_file(&store::backup(path)) {
        Ok(saves) => Ok(saves),
        Err(ReadError::Unreadable(e)) => Err(failed(e)),
        Err(ReadError::Broken(e)) => {
            diag_log(&format!("terminais salvos, cópia ilegível: {e}"));
            Ok(Saves::default())
        }
        Err(ReadError::Missing) => Ok(Saves::default()),
    }
}

/// Um arquivo que não presta é guardado ao lado, para a gravação não passar por cima dele nem da cópia.
fn set_aside_broken(path: &Path) -> std::io::Result<()> {
    match store::parse_file::<Saves>(path) {
        Ok(_) | Err(ReadError::Missing) => Ok(()),
        Err(ReadError::Unreadable(e)) => Err(e),
        Err(ReadError::Broken(_)) => {
            let aside = free_aside(path);
            std::fs::rename(path, &aside)?;
            diag_log(&format!("terminais salvos: arquivo ilegível guardado em {}", aside.display()));
            Ok(())
        }
    }
}

/// `.estragado`, sem passar por cima de um guardado antes (`.2.estragado`, `.3.estragado`…).
fn free_aside(path: &Path) -> PathBuf {
    let mut aside = path.with_extension("json.estragado");
    let mut number = 1;
    while aside.exists() {
        number += 1;
        aside = path.with_extension(format!("json.{number}.estragado"));
    }
    aside
}

#[cfg(test)]
mod tests;
#[cfg(all(test, windows))]
mod live_tests;
