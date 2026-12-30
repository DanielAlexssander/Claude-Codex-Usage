//! Quando a IA respondeu pela última vez, pelo registro da conversa do Claude Code.
//!
//! O estado do arquivo de sessão não basta para saber se uma tarefa terminou: o Claude também fica
//! "ocupado" sozinho, ao compactar a conversa de um terminal parado. Isso não gera resposta.

mod notice;

use crate::terminal::SessionId;
use notice::Notice;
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
    api_error: Option<String>,
    quota_limits: Option<QuotaLimits>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuotaLimits {
    /// segundos desde 1970
    resets_at: Option<i64>,
}

/// `type` da linha que o Claude Code escreve a cada pedido que envia à IA.
const REQUEST: &str = "api-request";
/// `apiError` da mensagem que o próprio Claude Code escreve quando o uso da conta acaba.
const LIMIT_REACHED: &str = "usage_limit_reached";

/// O uso acabou no meio da conversa, e nada foi respondido depois.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limit {
    /// ms epoch de quando o uso volta, se informado
    pub resets_at: Option<i64>,
    /// ms epoch de quando o Claude avisou que vai continuar sozinho, se isso ainda vale
    pub scheduled_at: Option<i64>,
}

/// Como a conversa está no registro.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Last {
    /// ms epoch da última resposta da IA
    pub answered: Option<i64>,
    pub limit: Option<Limit>,
    /// depois do limite já houve outro pedido à IA, que ainda não foi recusado nem respondido
    pub asked_again: bool,
}

struct Known {
    path: PathBuf,
    /// tamanho e data do arquivo nesta leitura
    version: (u64, Option<SystemTime>),
    last: Last,
}

/// O que já foi lido: um registro só é relido quando muda.
#[derive(Default)]
pub struct Transcripts {
    known: HashMap<String, Known>,
}

impl Transcripts {
    /// A última resposta da conversa `id`; `None` se não há registro.
    pub fn last(&mut self, projects: &[PathBuf], id: &str) -> Option<Last> {
        // o id vem de um arquivo e vira nome de outro
        SessionId::parse(id)?;
        let known = self.known.remove(id);
        let path = known.as_ref().map(|k| k.path.clone()).filter(|p| p.is_file()).or_else(|| find(projects, id))?;
        let version = std::fs::metadata(&path).map(|m| (m.len(), m.modified().ok())).ok()?;
        let last = match known {
            Some(k) if k.version == version && k.path == path => k.last,
            _ => last_answer(&path).unwrap_or_else(|e| {
                crate::diag_log(&format!("registro da conversa: {e}"));
                Last::default()
            }),
        };
        self.known.insert(id.to_string(), Known { path, version, last });
        Some(last)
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
fn last_answer(path: &Path) -> io::Result<Last> {
    let mut file = File::open(path)?;
    let mut start = file.metadata()?.len();
    let limit = start.saturating_sub(MAX_READ);
    // começo de uma linha cortada pelo pedaço já lido
    let mut rest: Vec<u8> = Vec::new();
    // os avisos sobre o uso não são uma resposta: a procura continua atrás deles
    let mut usage = Usage::default();
    while start > limit {
        let size = CHUNK.min(start - limit);
        start -= size;
        file.seek(SeekFrom::Start(start))?;
        let mut chunk = vec![0; size as usize];
        file.read_exact(&mut chunk)?;
        chunk.append(&mut rest);
        // a primeira linha pode estar pela metade, menos no começo do arquivo
        let complete = if start == 0 { 0 } else { chunk.iter().position(|&b| b == b'\n').map_or(chunk.len(), |at| at + 1) };
        for line in chunk[complete..].rsplit(|&b| b == b'\n') {
            match event(line) {
                Some(Event::Answered(at)) => return Ok(usage.last(Some(at))),
                Some(Event::Usage(older)) => usage = usage.after(older),
                None => {}
            }
        }
        chunk.truncate(complete);
        rest = chunk;
    }
    Ok(usage.last(None))
}

/// O que o registro diz do uso depois da última resposta, juntado do mais novo para o mais antigo.
#[derive(Clone, Copy, Default)]
struct Usage {
    limited: bool,
    resets_at: Option<i64>,
    /// `Some(None)`: a continuação foi cancelada
    schedule: Option<Option<i64>>,
    /// o uso voltou: o que veio antes não vale mais
    over: bool,
    /// houve um pedido depois do limite
    asked_again: bool,
}

impl Usage {
    /// Com mais um registro, mais antigo que os anteriores: em caso de conflito, vale o mais novo.
    fn after(self, older: UsageEvent) -> Self {
        if self.over {
            return self;
        }
        match older {
            UsageEvent::Reached { resets_at } => Usage { limited: true, resets_at: self.resets_at.or(resets_at), ..self },
            UsageEvent::Notice(Notice::Scheduled { said_at, resets_at }) => Usage {
                limited: true,
                resets_at: self.resets_at.or(resets_at),
                schedule: self.schedule.or(Some(Some(said_at))),
                ..self
            },
            UsageEvent::Notice(Notice::Cancelled) => Usage { schedule: self.schedule.or(Some(None)), ..self },
            UsageEvent::Notice(Notice::Over) => Usage { over: true, ..self },
            UsageEvent::Asked => Usage { asked_again: self.asked_again || !self.limited, ..self },
        }
    }

    fn last(self, answered: Option<i64>) -> Last {
        let limit = self.limited.then_some(Limit { resets_at: self.resets_at, scheduled_at: self.schedule.flatten() });
        Last { answered, limit, asked_again: self.asked_again && self.limited }
    }
}

enum UsageEvent {
    /// um pedido foi recusado por falta de uso
    Reached { resets_at: Option<i64> },
    Notice(Notice),
    /// um pedido foi enviado à IA
    Asked,
}

enum Event {
    Answered(i64),
    Usage(UsageEvent),
}

fn event(bytes: &[u8]) -> Option<Event> {
    let line: Line = serde_json::from_slice(bytes).ok()?;
    if line.is_sidechain {
        return None;
    }
    if line.r#type == REQUEST {
        return Some(Event::Usage(UsageEvent::Asked));
    }
    if line.r#type != "assistant" {
        return notice::read(&line.r#type, bytes).map(|n| Event::Usage(UsageEvent::Notice(n)));
    }
    if line.api_error.as_deref() == Some(LIMIT_REACHED) {
        let resets_at = line.quota_limits.and_then(|q| q.resets_at).map(|secs| secs.saturating_mul(1000));
        return Some(Event::Usage(UsageEvent::Reached { resets_at }));
    }
    let at = chrono::DateTime::parse_from_rfc3339(line.timestamp.as_deref()?).ok()?;
    Some(Event::Answered(at.timestamp_millis()))
}

#[cfg(test)]
mod tests;
