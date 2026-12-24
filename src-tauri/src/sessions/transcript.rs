//! Quando a IA respondeu pela última vez, pelo registro da conversa do Claude Code.
//!
//! O estado do arquivo de sessão não basta para saber se uma tarefa terminou: o Claude também fica
//! "ocupado" sozinho, ao compactar a conversa de um terminal parado. Isso não gera resposta.

use crate::terminal::SessionId;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const CHUNK: u64 = 64 * 1024;
/// Depois da última resposta só há avisos e anexos; muito mais que isso não vale a leitura.
const MAX_READ: u64 = 4 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    r#type: String,
    timestamp: Option<String>,
    #[serde(default)]
    is_sidechain: bool,
}

struct Known {
    path: PathBuf,
    /// tamanho e data do arquivo nesta leitura
    version: (u64, Option<SystemTime>),
    answered: Option<i64>,
}

/// O que já foi lido: um registro só é relido quando muda.
#[derive(Default)]
pub struct Transcripts {
    known: HashMap<String, Known>,
}

impl Transcripts {
    /// ms epoch da última resposta da conversa `id`; `None` se não há resposta ou registro.
    pub fn answered_at(&mut self, projects: &[PathBuf], id: &str) -> Option<i64> {
        // o id vem de um arquivo e vira nome de outro
        SessionId::parse(id)?;
        let known = self.known.remove(id);
        let path = known.as_ref().map(|k| k.path.clone()).filter(|p| p.is_file()).or_else(|| find(projects, id))?;
        let version = std::fs::metadata(&path).map(|m| (m.len(), m.modified().ok())).ok()?;
        let answered = match known {
            Some(k) if k.version == version && k.path == path => k.answered,
            _ => last_answer(&path).unwrap_or_else(|e| {
                crate::diag_log(&format!("registro da conversa: {e}"));
                None
            }),
        };
        self.known.insert(id.to_string(), Known { path, version, answered });
        answered
    }

    pub fn keep_only(&mut self, ids: &[&str]) {
        self.known.retain(|id, _| ids.contains(&id.as_str()));
    }
}

/// `projects/<pasta>/<id>.jsonl`: a pasta é a de quando a conversa começou, não a atual.
fn find(projects: &[PathBuf], id: &str) -> Option<PathBuf> {
    let name = format!("{id}.jsonl");
    projects
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path().join(&name))
        .find(|path| path.is_file())
}

/// Lê de trás para a frente até achar uma resposta da IA.
fn last_answer(path: &Path) -> io::Result<Option<i64>> {
    let mut file = File::open(path)?;
    let mut start = file.metadata()?.len();
    let limit = start.saturating_sub(MAX_READ);
    // começo de uma linha cortada pelo pedaço já lido
    let mut rest: Vec<u8> = Vec::new();
    while start > limit {
        let size = CHUNK.min(start - limit);
        start -= size;
        file.seek(SeekFrom::Start(start))?;
        let mut chunk = vec![0; size as usize];
        file.read_exact(&mut chunk)?;
        chunk.append(&mut rest);
        // a primeira linha pode estar pela metade, menos no começo do arquivo
        let complete = if start == 0 { 0 } else { chunk.iter().position(|&b| b == b'\n').map_or(chunk.len(), |at| at + 1) };
        if let Some(at) = chunk[complete..].rsplit(|&b| b == b'\n').find_map(answer_time) {
            return Ok(Some(at));
        }
        chunk.truncate(complete);
        rest = chunk;
    }
    Ok(None)
}

fn answer_time(line: &[u8]) -> Option<i64> {
    let line: Line = serde_json::from_slice(line).ok()?;
    let at = chrono::DateTime::parse_from_rfc3339(line.timestamp.as_deref()?).ok()?;
    (line.r#type == "assistant" && !line.is_sidechain).then(|| at.timestamp_millis())
}

#[cfg(test)]
mod tests;
