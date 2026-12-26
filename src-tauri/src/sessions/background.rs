//! Conversas do Claude em segundo plano: o terminal que as mostra tem o estado e a conversa delas.

use super::{claude_session, is_claude_name, real_parent, ClaudeFile, ProcInfo, TerminalSession};
use std::collections::HashMap;

/// Depois de um tempo parado, o Claude passa a conversa para uma sessão em segundo plano e o terminal só
/// a mostra: o arquivo dele para de mudar, e o estado e a conversa são os da outra.
pub(super) fn with_parked(file: ClaudeFile, jobs: &HashMap<String, ClaudeFile>) -> ClaudeFile {
    let job = file.parked_job_id.as_ref().and_then(|id| jobs.get(id));
    let Some(job) = job.filter(|_| file.status.as_deref() != Some("busy")).cloned() else { return file };
    let replaces = file.session_id.clone().filter(|old| job.session_id.as_ref().is_some_and(|new| new != old));
    ClaudeFile {
        name: job.name.or(file.name),
        status: job.status,
        status_updated_at: job.status_updated_at,
        session_id: job.session_id.or(file.session_id),
        updated_at: job.updated_at,
        replaces,
        ..file
    }
}

/// A sessão em segundo plano de um `claude attach <jobId>`.
fn attached_job<'a>(proc: &ProcInfo, jobs: &'a HashMap<String, ClaudeFile>) -> Option<&'a ClaudeFile> {
    match proc.args.as_slice() {
        [command, job, ..] if command == "attach" => jobs.get(job),
        _ => None,
    }
}

/// A conversa em segundo plano que o terminal `pid` mostra. Ao reabrir com `--resume` uma que ainda está
/// viva, o Claude não grava arquivo de sessão: abre um filho `claude attach <jobId>`.
pub(super) fn shown_by<'a>(
    pid: u32,
    procs: &HashMap<u32, ProcInfo>,
    jobs: &'a HashMap<String, ClaudeFile>,
) -> Option<&'a ClaudeFile> {
    let own = procs.get(&pid).and_then(|proc| attached_job(proc, jobs));
    own.or_else(|| {
        procs
            .iter()
            .filter(|(&child, proc)| is_claude_name(&proc.name) && real_parent(child, procs) == Some(pid))
            .find_map(|(_, proc)| attached_job(proc, jobs))
    })
}

/// O terminal com os dados da conversa que ele mostra; o processo e a hora em que abriu são os dele.
pub(super) fn attached_session(pid: u32, proc: &ProcInfo, job: &ClaudeFile) -> TerminalSession {
    let started_at = i64::try_from(proc.started_secs).ok().map(|secs| secs * 1000);
    claude_session(ClaudeFile { pid, started_at, ..job.clone() }, proc)
}
