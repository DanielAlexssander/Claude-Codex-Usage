use super::*;
use crate::recovery::actions::SaveResult;
use crate::recovery::store::Store;
use crate::recovery::{describe, transcript_in, FILE};
use crate::sessions::{sample_session, Provider, Resume, TerminalSession, TerminalState};
use std::path::PathBuf;

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ccu-reabrir-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Um terminal do Claude; `""`: sem conversa.
fn saved(session: &str) -> Saved {
    Saved {
        provider: Provider::Claude,
        profile: 0,
        cwd: "/dev/app".into(),
        session: (!session.is_empty()).then(|| session.into()),
        chrome: false,
        code_mode: false,
        title: None,
        last_activity: None,
        reopened_at: None,
    }
}

fn set(sessions: &[&str]) -> SaveSet {
    SaveSet::new(None, 1, false, sessions.iter().map(|s| saved(s)).collect())
}

fn ids<'a>(list: impl IntoIterator<Item = &'a Saved>) -> Vec<&'a str> {
    list.into_iter().map(|s| s.session.as_deref().unwrap_or("-")).collect()
}

/// Sem ler `~/.claude`: toda conversa tem registro, menos as que começam com "sumida".
fn recorded(saved: &Saved) -> bool {
    saved.session.as_deref().is_some_and(|id| !id.starts_with("sumida"))
}

fn recovery(dir: &TempDir, lost: &[&str]) -> Recovery {
    let mut recovery = Recovery::load(&dir.0, false);
    recovery.transcripts = recorded;
    let lost = lost.iter().map(|s| saved(s)).collect();
    *recovery.store.lock().unwrap() = Store { lost, ..Store::default() };
    recovery
}

/// Os perdidos que ainda esperam.
fn waiting(recovery: &Recovery) -> Vec<String> {
    let store = recovery.store.lock().unwrap();
    ids(store.waiting()).into_iter().map(Into::into).collect()
}

/// Abre de mentira um salvo (ou um terminal dele): as conversas que seriam abertas e quantas já estavam.
fn choose(recovery: &Recovery, set: &SaveSet, index: Option<usize>, open: &[Saved]) -> (Vec<String>, usize) {
    let mut opened = Vec::new();
    let result = recovery.reopen_chosen(set, index, open, |s| {
        opened.push(s.session.clone().unwrap_or_else(|| "-".into()));
        Ok(())
    });
    (opened, result.unwrap().already_open)
}

/// O mesmo para "Reabrir todos".
fn reopen_lost(recovery: &Recovery, open: &[Saved]) -> Vec<String> {
    let mut opened = Vec::new();
    recovery.reopen_lost(open, |s| {
        opened.push(s.session.clone().unwrap_or_else(|| "-".into()));
        Ok(())
    });
    opened
}

// ---------------- em dobro depois do reinício ----------------

#[test]
fn what_opens_from_a_save_leaves_the_lost_ones_before_opening() {
    let dir = TempDir::new("salvos-antes");
    let recovery = recovery(&dir, &["a", "b"]);
    let mut seen = Vec::new();

    recovery.reopen_chosen(&set(&["a", "b"]), Some(0), &[], |_| {
        seen = waiting(&recovery);
        Ok(())
    })
    .unwrap();

    assert_eq!(seen, ["b"], "marcado antes de abrir");
    assert_eq!(reopen_lost(&recovery, &[]), ["b"], "o outro caminho não abre o mesmo de novo");
}

#[test]
fn reopening_the_lost_ones_skips_and_forgets_what_is_already_open() {
    let dir = TempDir::new("perdidos-abertos");
    let recovery = recovery(&dir, &["a", "b"]);

    assert_eq!(reopen_lost(&recovery, &[saved("a")]), ["b"]);

    assert!(waiting(&recovery).is_empty());
    assert_eq!(ids(&recovery.store.lock().unwrap().lost), ["b"], "o que já estava aberto sai da lista");
}

#[test]
fn with_nothing_open_all_the_lost_ones_open_and_stay_marked() {
    let dir = TempDir::new("perdidos-normal");
    let recovery = recovery(&dir, &["a", "b"]);
    let mut opened = Vec::new();

    let result = recovery.reopen_lost(&[], |s| {
        opened.push(s.session.clone().unwrap());
        if opened.len() == 2 { Err("sem pasta".into()) } else { Ok(()) }
    });

    assert_eq!((result.opened, result.failures), (1, vec!["sem pasta".to_string()]));
    assert_eq!(opened, ["a", "b"]);
    assert!(waiting(&recovery).is_empty());
    assert_eq!(recovery.store.lock().unwrap().lost.len(), 2);
}

#[test]
fn a_second_click_before_the_process_exists_opens_nothing() {
    let dir = TempDir::new("duas-vezes");
    let recovery = recovery(&dir, &[]);
    let empty = SaveSet::new(None, 1, false, vec![Saved { cwd: "/dev/vazio".into(), ..saved("") }]);
    for set in [set(&["a"]), empty] {
        let first = choose(&recovery, &set, None, &[]);
        assert_eq!((first.0.len(), first.1), (1, 0));
        assert_eq!(choose(&recovery, &set, None, &[]), (vec![], 1));
    }
}

#[test]
fn what_opened_from_the_lost_ones_is_not_opened_again_from_a_save() {
    let dir = TempDir::new("cruzado");
    let recovery = recovery(&dir, &["a"]);
    reopen_lost(&recovery, &[]);
    assert_eq!(choose(&recovery, &set(&["a"]), None, &[]), (vec![], 1));
}

#[test]
fn what_failed_to_open_is_not_remembered() {
    let dir = TempDir::new("falhou");
    let recovery = recovery(&dir, &[]);
    recovery.reopen_chosen(&set(&["a"]), None, &[], |_| Err("sem pasta".into())).unwrap();
    assert_eq!(choose(&recovery, &set(&["a"]), None, &[]).0, ["a"]);
}

#[test]
fn two_empty_terminals_of_one_folder_are_still_two() {
    let dir = TempDir::new("dois-vazios");
    let recovery = recovery(&dir, &["", ""]);
    let two = set(&["", ""]);
    assert_eq!(choose(&recovery, &two, Some(0), &[]).0, ["-"]);
    assert_eq!(waiting(&recovery), ["-"]);
    // o que acabou de abrir é o primeiro perdido; o segundo ainda falta
    assert_eq!(reopen_lost(&recovery, &[]), ["-"]);
    assert_eq!(choose(&recovery, &two, None, &[]), (vec![], 2));

    let again = TempDir::new("dois-vazios-um-a-um");
    let recovery = self::recovery(&again, &[]);
    choose(&recovery, &two, Some(0), &[]);
    assert_eq!(choose(&recovery, &two, Some(1), &[]).0, ["-"]);
    assert_eq!(choose(&recovery, &two, Some(1), &[]).0.len(), 0);
}

#[test]
fn opening_an_empty_terminal_does_not_take_a_lost_conversation_with_it() {
    let dir = TempDir::new("vazio-e-conversa");
    let recovery = recovery(&dir, &["a"]);
    choose(&recovery, &set(&[""]), None, &[]);
    assert_eq!(waiting(&recovery), ["a"]);
}

fn terminal(pid: u32, conversation: &str) -> TerminalSession {
    TerminalSession {
        pid,
        provider: Provider::Claude,
        account: None,
        cwd: "/dev/app".into(),
        state: TerminalState::Idle,
        resume: Resume { session_id: Some(conversation.into()), ..Resume::default() },
        ..sample_session()
    }
}

fn close_all(recovery: &Recovery, sessions: Vec<TerminalSession>) -> SaveResult {
    let described = describe(sessions, &mut Rollouts::default());
    let look = |_| Some(TerminalState::Idle);
    recovery.close_and_note(described, None, false, look, |_| Ok(()), Vec::new).unwrap()
}

#[test]
fn what_save_and_close_closed_can_be_opened_again_right_away() {
    let dir = TempDir::new("fechado");
    let recovery = recovery(&dir, &[]);
    let conversation = set(&["a"]);
    let empty = SaveSet::new(None, 1, false, vec![Saved { cwd: "/dev/vazio".into(), ..saved("") }]);
    for set in [&conversation, &empty] {
        choose(&recovery, set, None, &[]);
    }

    close_all(&recovery, vec![terminal(1, "a")]);
    assert_eq!(choose(&recovery, &conversation, None, &[]).0, ["a"]);
    assert_eq!(choose(&recovery, &empty, None, &[]).0.len(), 0, "o vazio não foi fechado");

    // o vazio tem um id, mas nenhum registro
    close_all(&recovery, vec![TerminalSession { cwd: "/dev/vazio".into(), ..terminal(2, "sumida") }]);
    assert_eq!(choose(&recovery, &empty, None, &[]).0, ["-"]);
}

#[test]
fn what_the_app_opened_counts_only_for_a_while() {
    let start = Instant::now();
    let recent = Recent::default().with(saved("a"), start);
    assert_eq!(ids(&recent.alive(start + RECENT - Duration::from_millis(1))), ["a"]);
    assert!(recent.alive(start + RECENT).is_empty());
}

// ---------------- conversa sem registro ----------------

fn stored(recovery: &Recovery) -> Vec<Vec<String>> {
    let list = recovery.shelf.all().unwrap().list;
    list.iter().map(|s| ids(&s.terminals).into_iter().map(Into::into).collect()).collect()
}

#[test]
fn a_claude_without_a_record_is_saved_without_a_conversation() {
    let dir = TempDir::new("vazia-ao-salvar");
    let recovery = recovery(&dir, &[]);
    let sessions = || vec![terminal(1, "a"), terminal(2, "sumida")];

    recovery.save_described(describe(sessions(), &mut Rollouts::default()), None).unwrap();
    assert_eq!(stored(&recovery), [["a", "-"]]);

    let result = close_all(&recovery, sessions());
    assert_eq!((stored(&recovery)[0].clone(), result.closed), (vec!["a".into(), "-".into()], 2));
}

#[test]
fn a_conversation_moved_to_the_background_keeps_its_id_even_without_a_record() {
    let dir = TempDir::new("segundo-plano-ao-salvar");
    let recovery = recovery(&dir, &[]);
    let mut moved = terminal(1, "sumida");
    moved.resume.replaces = Some("a".into());

    recovery.save_described(describe(vec![moved], &mut Rollouts::default()), None).unwrap();

    assert_eq!(stored(&recovery), [["sumida"]]);
}

#[test]
fn the_automatic_save_also_drops_the_conversation_without_a_record() {
    let dir = TempDir::new("vazia-no-automatico");
    let open = vec![saved("a"), saved("sumida")];
    Store { logon: "outro logon".into(), open, ..Store::default() }.save(&dir.0.join(FILE)).unwrap();
    let mut recovery = Recovery::load(&dir.0, true);
    recovery.transcripts = recorded;

    assert!(recovery.keep_automatic());

    assert_eq!(stored(&recovery), [["a", "-"]]);
    assert_eq!(waiting(&recovery), ["a", "sumida"], "os perdidos não mudam");
}

#[test]
fn a_conversation_claude_deleted_fails_and_the_others_open() {
    let dir = TempDir::new("apagada");
    let recovery = recovery(&dir, &["sumida"]);
    let gone = Saved { cwd: "/dev/velho".into(), ..saved("sumida") };
    let set = SaveSet::new(None, 1, false, vec![gone.clone(), saved("a")]);
    *recovery.store.lock().unwrap() = Store { lost: vec![gone.clone()], ..Store::default() };
    let mut opened = Vec::new();

    let result = recovery
        .reopen_chosen(&set, None, &[], |s| {
            opened.push(s.session.clone().unwrap());
            Ok(())
        })
        .unwrap();

    assert_eq!((opened, result.opened), (vec!["a".to_string()], 1));
    assert_eq!(result.failures, ["A conversa de velho não existe mais: o Claude apaga as antigas."]);
    assert_eq!(waiting(&recovery), ["sumida"], "nada foi aberto para ele");
    // nada foi lembrado: o aviso se repete
    assert_eq!(choose(&recovery, &set, Some(0), &[]), (vec![], 0));
    // aberta, não há o que avisar
    assert_eq!(choose(&recovery, &set, Some(0), &[gone]), (vec![], 1));
}

#[test]
fn the_lost_ones_without_a_record_open_as_before() {
    let dir = TempDir::new("perdida-sem-registro");
    let recovery = recovery(&dir, &["sumida"]);
    assert_eq!(reopen_lost(&recovery, &[]), ["sumida"]);
}

#[test]
fn a_record_that_cannot_be_looked_up_is_not_taken_for_missing() {
    let dir = TempDir::new("registros");
    let project = dir.0.join("ok/projects/app");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("a.jsonl"), b"{}").unwrap();
    let found = |dirs: &[PathBuf], id| transcript_in(dirs, &saved(id)).map_err(|e| e.kind());

    assert_eq!(found(&[dir.0.join("ok")], "a"), Ok(true));
    assert_eq!(found(&[dir.0.join("ok"), dir.0.join("nao-existe")], "b"), Ok(false));
    // um arquivo no lugar da pasta de projetos: não dá para afirmar nada
    std::fs::create_dir_all(dir.0.join("ruim")).unwrap();
    std::fs::write(dir.0.join("ruim/projects"), b"").unwrap();
    assert!(found(&[dir.0.join("ruim")], "a").is_err());
    assert_eq!(found(&[dir.0.join("ruim"), dir.0.join("ok")], "a"), Ok(true), "achada em outra: basta");
}
