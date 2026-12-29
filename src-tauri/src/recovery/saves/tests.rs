use super::*;
use crate::recovery::actions::{confirming_gone, reopen_set, resumable, save, save_and_close, SavedSet};
use crate::recovery::codex::Rollouts;
use crate::recovery::store::Store;
use crate::recovery::{describe, open_now, saved_sessions, Noted, Recovery, FILE};
use crate::sessions::{sample_session, Resume, TerminalSession, TerminalState, GONE};
use std::path::PathBuf;

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ccu-salvos-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
    fn shelf(&self) -> Shelf {
        Shelf::open(self.0.join(SAVES_FILE))
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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

fn set(automatic: bool, at: i64, sessions: &[&str]) -> SaveSet {
    SaveSet::new(None, at, automatic, sessions.iter().map(|s| saved(s, 1)).collect())
}

fn times(saves: &Saves) -> Vec<i64> {
    saves.list.iter().map(|s| s.saved_at).collect()
}

// ---------------- dados ----------------

#[test]
fn only_the_ten_newest_automatic_ones_stay_and_the_users_are_never_cut() {
    let mut saves = Saves::default().with(set(false, 1, &["meu"]));
    for at in 2..=14 {
        saves = saves.with(set(true, at, &[&at.to_string()]));
    }
    assert_eq!(times(&saves), [14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 1], "mais novo primeiro");
    assert_eq!(saves.list.iter().filter(|s| s.automatic).count(), MAX_AUTOMATIC);
    for at in 20..40 {
        saves = saves.with(set(false, at, &["meu"]));
    }
    assert_eq!(saves.list.iter().filter(|s| !s.automatic).count(), 21);
}

#[test]
fn an_automatic_one_with_the_same_conversations_replaces_the_older() {
    let first = Saves::default().with(set(false, 1, &["a", "b"])).with(set(true, 2, &["a", "b"]));
    let id = first.list[0].id.clone();
    let named = first.renamed(&id, Some("projeto".into()));

    let again = named.with(set(true, 3, &["b", "a"]));
    assert_eq!(times(&again), [3, 1], "o do usuário fica");
    assert_eq!(again.list[0].name.as_deref(), Some("projeto"), "o nome dado não se perde");

    assert_eq!(times(&again.with(set(true, 4, &["a"]))), [4, 3, 1]);
    // dois sem conversa na mesma pasta não são o mesmo conjunto que um só
    let empty = Saves::default().with(set(true, 1, &["", ""])).with(set(true, 2, &[""]));
    assert_eq!(times(&empty), [2, 1]);
}

#[test]
fn an_empty_set_changes_nothing_and_ids_never_repeat() {
    assert_eq!(Saves::default().with(set(false, 1, &[])), Saves::default());
    assert_ne!(set(false, 7, &["a"]).id, set(false, 7, &["a"]).id, "no mesmo milissegundo");
}

#[test]
fn renaming_and_deleting_return_a_new_list() {
    let saves = Saves::default().with(set(false, 1, &["a"])).with(set(false, 2, &["b"]));
    let id = saves.list[1].id.clone();

    let renamed = saves.renamed(&id, Some("  trabalho ".into()));
    assert_eq!(renamed.find(&id).unwrap().name.as_deref(), Some("trabalho"));
    assert_eq!(saves.find(&id).unwrap().name, None, "o original não muda");
    assert_eq!(renamed.renamed(&id, Some("   ".into())).find(&id).unwrap().name, None);

    let without = saves.without(&id);
    assert_eq!((times(&without), times(&saves)), (vec![2], vec![2, 1]));
    assert!(without.find(&id).is_none());
}

#[test]
fn names_are_trimmed_cut_by_character_and_without_control_characters() {
    let clean = |text: &str| clean_name(Some(text.into()));
    assert_eq!(clean("  meu nome \n"), Some("meu nome".into()));
    assert_eq!(clean("a\u{1b}b\tc\u{7f}"), Some("abc".into()));
    assert_eq!(clean(" \r\n\t "), None);
    assert_eq!(clean(&"ç".repeat(80)), Some("ç".repeat(60)));
    assert_eq!(clean(&format!("{} fim", "a".repeat(59))), Some("a".repeat(59)), "sem espaço sobrando no fim");
    assert_eq!(clean_name(None), None);
    assert_eq!(SaveSet::new(Some(" x ".into()), 1, false, vec![]).name.as_deref(), Some("x"));
}

#[test]
fn each_open_terminal_accounts_for_at_most_one_saved() {
    let two = [saved("", 1), saved("", 1)];
    assert_eq!(missing(&two, &[saved("", 9)]).len(), 1);
    assert_eq!(missing(&two, &[saved("", 9), saved("", 9)]).len(), 0);
    assert_eq!(missing(&two, &[]).len(), 2);
}

#[test]
fn the_same_conversation_is_matched_before_the_same_folder() {
    let wanted = [saved("", 1), saved("b", 2)];
    assert_eq!(ids(&missing(&wanted, &[saved("b", 9)])), ["-"], "a conversa aberta não é aberta de novo");
    assert_eq!(ids(&missing(&wanted, &[saved("outra", 9)])), ["b"]);
}

#[test]
fn a_saved_conversation_opens_beside_an_unidentified_one_of_the_same_folder() {
    let codex = |session: &str| Saved { provider: Provider::Codex, ..saved(session, 1) };
    assert_eq!(ids(&missing(&[codex("x")], &[codex("")])), ["x"]);
    assert_eq!(ids(&missing(&[saved("x", 1)], &[saved("", 9)])), ["x"]);
    // sem conversa no salvo, vale a pasta
    assert!(missing(&[saved("", 1)], &[saved("y", 9)]).is_empty());
}

#[test]
fn an_automatic_one_with_a_name_is_neither_counted_nor_cut() {
    let first = Saves::default().with(set(true, 1, &["meu"]));
    let mut saves = first.renamed(&first.list[0].id, Some("guardar".into()));
    for at in 2..=14 {
        saves = saves.with(set(true, at, &[&at.to_string()]));
    }
    assert_eq!(times(&saves), [14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 1]);
    assert_eq!(saves.list.iter().filter(|s| s.name.is_none()).count(), MAX_AUTOMATIC);
}

#[test]
fn what_is_missing_opens_with_the_most_recent_last() {
    let wanted = [saved("novo", 30), saved("velho", 10), saved("meio", 20)];
    assert_eq!(ids(&missing(&wanted, &[])), ["velho", "meio", "novo"]);
}

#[test]
fn a_conversation_that_changed_its_id_is_followed_in_every_save() {
    let codex = Saved { provider: Provider::Codex, ..saved("velha", 1) };
    let mixed = SaveSet::new(None, 3, false, vec![saved("velha", 1), saved("outra", 1), codex]);
    let saves = Saves::default().with(set(true, 1, &["velha"])).with(mixed);

    let next = saves.following(&[("velha".into(), "nova".into())]);

    assert_eq!(ids(&next.list[0].terminals), ["nova", "outra", "velha"], "o Codex não muda");
    assert_eq!(ids(&next.list[1].terminals), ["nova"]);
    assert_eq!(saves.following(&[("sumida".into(), "nova".into())]), saves);
    assert_eq!(saves.following(&[]), saves);
}

// ---------------- arquivo ----------------

#[test]
fn a_broken_file_comes_back_from_the_copy() {
    let dir = TempDir::new("copia");
    let shelf = dir.shelf();
    shelf.change(|s| s.with(set(false, 1, &["a"]))).unwrap();
    shelf.change(|s| s.with(set(false, 2, &["b"]))).unwrap();
    assert_eq!(dir.shelf().all().unwrap(), shelf.all().unwrap());

    std::fs::write(dir.0.join(SAVES_FILE), vec![0u8; 100]).unwrap();
    let back = dir.shelf();
    assert_eq!(times(&back.all().unwrap()), [1]);
    // gravar de novo não passa o arquivo estragado por cima da cópia boa
    back.change(|s| s.with(set(false, 3, &["c"]))).unwrap();
    std::fs::write(dir.0.join(SAVES_FILE), b"{").unwrap();
    assert_eq!(times(&dir.shelf().all().unwrap()), [1]);
}

#[test]
fn an_unreadable_file_is_kept_aside() {
    let dir = TempDir::new("estragado");
    std::fs::write(dir.0.join(SAVES_FILE), b"lixo").unwrap();

    let shelf = dir.shelf();
    assert_eq!(shelf.all().unwrap(), Saves::default());
    shelf.change(|s| s.with(set(false, 1, &["a"]))).unwrap();

    assert_eq!(std::fs::read(dir.0.join("salvos.json.estragado")).unwrap(), b"lixo");
}

/// Não dá para gravar: há uma pasta com o nome do arquivo novo.
fn unwritable(dir: &TempDir) -> Shelf {
    std::fs::create_dir(dir.0.join("salvos.json.novo")).unwrap();
    dir.shelf()
}

#[test]
fn a_failed_write_leaves_the_memory_as_it_was() {
    let dir = TempDir::new("falha");
    let shelf = unwritable(&dir);
    assert!(shelf.change(|s| s.with(set(false, 1, &["a"]))).is_err());
    assert_eq!(shelf.all().unwrap(), Saves::default());
    assert_eq!(shelf.change(Clone::clone), Ok(false), "sem mudança não há o que gravar");
}

// ---------------- reinício ----------------

fn annotate(dir: &TempDir, open: Vec<Saved>, clean_exit: bool) {
    let store = Store { logon: "outro logon".into(), clean_exit, open, lost: vec![saved("perdida", 1)] };
    store.save(&dir.0.join(FILE)).unwrap();
}

#[test]
fn a_restart_turns_the_open_terminals_into_a_save_and_the_lost_list_stays() {
    for clean_exit in [false, true] {
        let dir = TempDir::new(if clean_exit { "saida" } else { "queda" });
        annotate(&dir, vec![saved("a", 1), saved("b", 2)], clean_exit);
        let written = std::fs::metadata(dir.0.join(FILE)).unwrap().modified().unwrap();
        let written = written.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis();

        let mut recovery = Recovery::load(&dir.0, true);
        recovery.transcripts = |_| true;
        assert!(recovery.keep_automatic());

        let list = dir.shelf().all().unwrap().list;
        assert_eq!(list.len(), 1, "saída pedida: {clean_exit}");
        assert_eq!(ids(&list[0].terminals), ["a", "b"], "os perdidos antigos ficam de fora");
        assert_eq!((list[0].automatic, list[0].saved_at), (true, written as i64));
        assert_eq!(recovery.lost().len(), 3);
        assert_eq!(recovery.interrupted, !clean_exit);
        // o app é reiniciado sem nada ter sido anotado: não repete
        assert!(!Recovery::load(&dir.0, true).keep_automatic());
        assert_eq!(dir.shelf().all().unwrap().list.len(), 1);
    }
}

#[test]
fn a_deleted_automatic_save_does_not_come_back() {
    let dir = TempDir::new("apagado");
    annotate(&dir, vec![saved("a", 1)], false);
    let recovery = Recovery::load(&dir.0, true);
    recovery.keep_automatic();
    let id = recovery.saved_sets().unwrap()[0].id.clone();

    assert_eq!(recovery.delete_saved(&id), Ok(()));
    assert!(recovery.delete_saved(&id).is_err());
    assert!(recovery.rename_saved(&id, None).is_err());

    let again = Recovery::load(&dir.0, true);
    again.keep_automatic();
    assert!(again.saved_sets().unwrap().is_empty());
}

#[test]
fn a_second_operation_waits_for_the_first_even_after_a_panic() {
    let dir = TempDir::new("trava");
    let recovery = Recovery::load(&dir.0, false);
    let first = recovery.begin().unwrap();
    assert_eq!(recovery.begin().err().as_deref(), Some("Espere a operação anterior terminar."));
    assert!(recovery.reopen_saved("x", None).is_err());
    drop(first);
    let broken = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _operation = recovery.begin().unwrap();
        panic!("no meio");
    }));
    assert!(broken.is_err() && recovery.begin().is_ok());
}

// ---------------- salvar e fechar ----------------

fn terminal(pid: u32, provider: Provider, conversation: Option<&str>, state: TerminalState) -> TerminalSession {
    TerminalSession {
        pid,
        provider,
        account: None,
        project: format!("projeto{pid}"),
        cwd: format!("/dev/projeto{pid}"),
        state,
        resume: Resume {
            session_id: conversation.map(Into::into),
            // sem registros: nada é lido do Codex desta máquina
            codex_home: Some(std::env::temp_dir().join("ccu-sem-codex")),
            ..Resume::default()
        },
        ..sample_session()
    }
}

fn claude(pid: u32, state: TerminalState) -> TerminalSession {
    terminal(pid, Provider::Claude, Some(&format!("conversa{pid}")), state)
}

/// Na conferência antes de fechar, a IA continua parada.
fn still(_: u32) -> Option<TerminalState> {
    Some(TerminalState::Idle)
}

fn described(sessions: Vec<TerminalSession>) -> Vec<(TerminalSession, Noted)> {
    describe(sessions, &mut Rollouts::default())
}

#[test]
fn a_busy_ai_stops_everything_unless_forced() {
    let dir = TempDir::new("ocupada");
    let shelf = dir.shelf();
    let sessions = || {
        let starting = TerminalSession { starting: true, ..claude(4, TerminalState::Waiting) };
        vec![claude(1, TerminalState::Idle), claude(2, TerminalState::Working), claude(3, TerminalState::Waiting), starting]
    };

    let result = save_and_close(&shelf, described(sessions()), None, false, still, |_| panic!("não fecha")).unwrap();
    assert!(result.saved.is_none() && result.closed == 0 && result.kept.is_empty());
    assert_eq!(result.busy, ["projeto2", "projeto3"]);
    assert_eq!(dir.shelf().all().unwrap(), Saves::default(), "nada gravado");

    let mut closed = Vec::new();
    let close = |pid| {
        closed.push(pid);
        Ok(())
    };
    let result = save_and_close(&shelf, described(sessions()), Some("tudo".into()), true, still, close).unwrap();
    assert_eq!((closed, result.closed, result.busy.len()), (vec![1, 2, 3], 3, 0));
    let saved = result.saved.unwrap();
    assert_eq!((saved.name.as_deref(), saved.terminals.len()), (Some("tudo"), 4), "o que nem começou também é salvo");
    assert_eq!((result.kept[0].project.as_str(), result.kept[0].reason.as_str()), ("projeto4", "ainda não começou"));
}

#[test]
fn everything_is_on_disk_before_the_first_terminal_closes() {
    let dir = TempDir::new("ordem");
    let shelf = dir.shelf();
    let mut seen = Vec::new();
    let close = |pid| {
        let on_disk = dir.shelf().all().unwrap();
        seen.push((pid, on_disk.list.first().map_or(0, |s| s.terminals.len())));
        // nenhum Mutex travado durante o fechamento
        assert_eq!(shelf.all().unwrap().list.len(), 1);
        Ok(())
    };
    let sessions = vec![claude(1, TerminalState::Idle), claude(2, TerminalState::Idle)];
    save_and_close(&shelf, described(sessions), None, false, still, close).unwrap();
    assert_eq!(seen, [(1, 2), (2, 2)]);
}

#[test]
fn nothing_closes_if_the_save_cannot_be_written() {
    let dir = TempDir::new("sem-gravar");
    let shelf = unwritable(&dir);
    let sessions = described(vec![claude(1, TerminalState::Idle)]);
    assert!(save_and_close(&shelf, sessions, None, true, still, |_| panic!("não fecha")).is_err());
}

#[test]
fn a_codex_whose_conversation_is_unknown_stays_open() {
    let dir = TempDir::new("codex");
    let third = terminal(3, Provider::Codex, None, TerminalState::Idle);
    let extra = TerminalSession { account: Some("conta-extra".into()), ..third };
    let sessions = vec![
        terminal(1, Provider::Codex, None, TerminalState::Idle),
        terminal(2, Provider::Codex, Some("c"), TerminalState::Idle),
        extra,
    ];
    let mut closed = Vec::new();
    let close = |pid| {
        closed.push(pid);
        Ok(())
    };

    let result = save_and_close(&dir.shelf(), described(sessions), None, false, still, close).unwrap();

    assert_eq!(closed, [2]);
    assert_eq!(result.saved.unwrap().terminals.len(), 2, "só a conta que o app não abre fica fora");
    assert!(result.unsure.is_empty(), "sem conversa não há o que conferir");
    let reasons: Vec<&str> = result.kept.iter().map(|k| k.reason.as_str()).collect();
    assert_eq!(reasons, ["a conversa ainda não foi identificada", "conta do Codex que o app não abre"]);
}

#[test]
fn a_terminal_that_left_counts_as_closed_and_a_failure_is_reported() {
    let dir = TempDir::new("erros");
    let sessions = vec![claude(1, TerminalState::Idle), claude(2, TerminalState::Idle)];
    let close = |pid| Err(if pid == 1 { GONE.into() } else { "A IA não encerrou.".into() });

    let result = save_and_close(&dir.shelf(), described(sessions), None, false, still, close).unwrap();

    assert_eq!(result.closed, 1);
    assert_eq!((result.kept[0].project.as_str(), result.kept[0].reason.as_str()), ("projeto2", "A IA não encerrou."));
    assert_eq!(result.saved.unwrap().terminals.len(), 2);
}

#[test]
fn each_terminal_is_looked_at_again_right_before_closing() {
    let dir = TempDir::new("comecou");
    let sessions = || described((1..=4).map(|pid| claude(pid, TerminalState::Idle)).collect());
    let steps = std::cell::RefCell::new(Vec::new());
    let look = |pid| {
        steps.borrow_mut().push(format!("olha {pid}"));
        // o 1 passou a trabalhar, o 2 a perguntar, o 3 não dá mais para ver e o 4 saiu
        [TerminalState::Working, TerminalState::Waiting, TerminalState::Unknown].get(pid as usize - 1).copied()
    };
    let close = |pid| {
        steps.borrow_mut().push(format!("fecha {pid}"));
        Err(GONE.to_string())
    };

    let result = save_and_close(&dir.shelf(), sessions(), None, false, look, close).unwrap();

    assert_eq!(*steps.borrow(), ["olha 1", "olha 2", "olha 3", "olha 4", "fecha 4"]);
    assert_eq!((result.closed, result.saved.unwrap().terminals.len()), (1, 4));
    let reasons: Vec<&str> = result.kept.iter().map(|k| k.reason.as_str()).collect();
    assert_eq!(reasons, ["começou a trabalhar", "começou a trabalhar", "não deu para ver se a IA está trabalhando"]);

    let forced = save_and_close(&dir.shelf(), sessions(), None, true, |_| panic!("não olha"), |_| Ok(())).unwrap();
    assert_eq!((forced.closed, forced.kept.len()), (4, 0));
}

#[test]
fn saving_alone_closes_nothing_and_needs_something_to_save() {
    let dir = TempDir::new("salvar");
    let shelf = dir.shelf();
    let result = save(&shelf, described(vec![claude(1, TerminalState::Working)]), None).unwrap();
    assert_eq!((result.closed, result.busy.len(), result.saved.unwrap().automatic), (0, 0, false));

    let unknown = TerminalSession { account: Some("conta-extra".into()), ..terminal(1, Provider::Codex, None, TerminalState::Idle) };
    let unsaveable = described(vec![unknown]);
    assert_eq!(save(&shelf, unsaveable, None).err().as_deref(), Some("Nenhum terminal para salvar."));
    assert_eq!(save(&shelf, vec![], None).err().as_deref(), Some("Nenhum terminal para salvar."));
    assert_eq!(shelf.all().unwrap().list.len(), 1);
}

#[test]
fn every_open_terminal_is_saved_even_if_nothing_was_asked_in_it() {
    let dir = TempDir::new("todos");
    let codex = |pid, account: &str| TerminalSession {
        account: Some(account.into()),
        ..terminal(pid, Provider::Codex, None, TerminalState::Idle)
    };
    let starting = TerminalSession { starting: true, ..terminal(33, Provider::Claude, None, TerminalState::Waiting) };
    let mut sessions: Vec<TerminalSession> = (1..=30).map(|pid| claude(pid, TerminalState::Idle)).collect();
    sessions.extend([codex(31, "codex"), codex(32, "codex1"), starting]);

    let result = save(&dir.shelf(), described(sessions), None).unwrap();

    assert_eq!((result.kept.len(), result.unsure.len()), (0, 0));
    let stored = dir.shelf().all().unwrap().list[0].terminals.clone();
    assert_eq!(stored.len(), 33, "sem limite de quantidade");
    let empty: Vec<_> = stored[30..].iter().map(|s| (s.provider, s.profile, s.session.is_none())).collect();
    assert_eq!(empty, [(Provider::Codex, 0, true), (Provider::Codex, 1, true), (Provider::Claude, 0, true)]);
}

#[test]
fn the_interface_receives_the_contract_shape() {
    let dir = TempDir::new("contrato");
    let codex = Saved { provider: Provider::Codex, profile: 2, title: Some("t".into()), ..saved("s", 5) };
    let shelf = dir.shelf();
    shelf.change(|s| s.with(SaveSet::new(None, 9, false, vec![codex]))).unwrap();
    let set = shelf.all().unwrap().list[0].clone();

    let json = serde_json::to_value(SavedSet::from(&set)).unwrap();

    let terminal = serde_json::json!({
        "provider": "codex", "account": "codex2", "project": "app", "cwd": "/dev/app", "title": "t", "lastActivity": 5,
    });
    let expected = serde_json::json!({
        "id": set.id, "name": null, "savedAt": 9, "automatic": false, "terminals": [terminal],
    });
    assert_eq!(json, expected);
}

// ---------------- conversa desconhecida ----------------

/// Um `CODEX_HOME` de mentira, com o registro de uma conversa por `(id, pasta)`.
fn codex_home(dir: &TempDir, rollouts: &[(&str, &str)]) -> PathBuf {
    let home = dir.0.join("codex");
    std::fs::create_dir_all(home.join("sessions")).unwrap();
    for (id, cwd) in rollouts {
        let payload = serde_json::json!({ "id": id, "cwd": cwd, "source": "cli", "originator": "codex-tui" });
        let line = serde_json::json!({ "type": "session_meta", "payload": payload });
        std::fs::write(home.join("sessions").join(format!("{id}.jsonl")), format!("{line}\n")).unwrap();
    }
    home
}

fn codex_in(pid: u32, home: &std::path::Path, cwd: &str, resumed: Option<&str>, started: i64) -> TerminalSession {
    let session = terminal(pid, Provider::Codex, resumed, TerminalState::Idle);
    let resume = Resume { codex_home: Some(home.into()), ..session.resume.clone() };
    TerminalSession { cwd: cwd.into(), started_at: Some(started), resume, ..session }
}

#[test]
fn a_codex_without_a_conversation_makes_the_others_of_its_folder_doubtful() {
    let dir = TempDir::new("duvida");
    let home = codex_home(&dir, &[("novo", "/dev/a"), ("outro", "/dev/b"), ("c1", "/dev/c"), ("c2", "/dev/c")]);
    let sessions = || {
        vec![
            codex_in(1, &home, "/dev/a", None, 0),
            codex_in(2, &home, "/dev/a/", None, 0),
            codex_in(3, &home, "/dev/a", Some("dito"), 1),
            codex_in(4, &home, "/dev/b", None, 0),
            codex_in(5, &home, "/dev/c", None, 0),
            codex_in(6, &home, "/dev/c", None, 0),
        ]
    };

    let noted = described(sessions());

    let sure = |n: &Noted| if let Noted::Sure(s) = n { s.session.clone() } else { None };
    let known: Vec<Option<String>> = noted.iter().map(|(_, n)| sure(n)).collect();
    // o 3 diz a conversa dele, mas "novo" ficou sem dono e também pode ser dele
    assert_eq!(known[..4], [None, None, None, Some("outro".to_string())]);
    assert!(known[4].is_some() && known[5].is_some(), "todos com conversa: nada a duvidar");
    assert!(matches!(&noted[0].1, Noted::Doubtful(_, why) if why == "a conversa ainda não foi identificada"));
    let result = save(&dir.shelf(), noted, None).unwrap();
    assert_eq!((result.saved.unwrap().terminals.len(), result.kept.len()), (6, 0), "todos entram");
    assert_eq!(result.unsure, ["projeto3"]);
    // a anotação de minuto em minuto continua como era
    let annotated = saved_sessions(sessions(), &mut Rollouts::default());
    assert_eq!(annotated.len(), 6);
    assert_eq!(annotated[2].session.as_deref(), Some("novo"));
}

#[test]
fn a_claude_without_a_conversation_id_is_not_closed() {
    let dir = TempDir::new("sem-id");
    let sessions = vec![terminal(1, Provider::Claude, None, TerminalState::Idle), claude(2, TerminalState::Idle)];
    let mut closed = Vec::new();
    let close = |pid| {
        closed.push(pid);
        Ok(())
    };

    let result = save_and_close(&dir.shelf(), described(sessions), None, true, still, close).unwrap();

    assert_eq!((closed, result.saved.unwrap().terminals.len()), (vec![2], 2));
    assert_eq!(result.kept[0].reason, "a conversa ainda não foi identificada");
}

#[test]
fn a_terminal_whose_state_is_unknown_is_saved_but_only_closed_when_forced() {
    let dir = TempDir::new("sem-tela");
    let sessions = || vec![claude(1, TerminalState::Idle), claude(2, TerminalState::Unknown)];
    let run = |force| {
        let mut closed = Vec::new();
        let close = |pid| {
            closed.push(pid);
            Ok(())
        };
        let result = save_and_close(&dir.shelf(), described(sessions()), None, force, still, close).unwrap();
        (closed, result)
    };

    let (closed, result) = run(false);
    assert!(result.busy.is_empty(), "esperar por ela poderia não acabar nunca");
    assert_eq!((closed, result.closed, result.saved.unwrap().terminals.len()), (vec![1], 1, 2));
    let kept = &result.kept[0];
    assert_eq!((kept.project.as_str(), kept.reason.as_str()), ("projeto2", "não deu para ver se a IA está trabalhando"));

    let (closed, result) = run(true);
    assert_eq!((closed, result.kept.len()), (vec![1, 2], 0));
}

// ---------------- leitura que falha ----------------

#[test]
fn a_file_that_cannot_be_read_now_is_neither_moved_nor_written_over() {
    let dir = TempDir::new("sem-leitura");
    let path = dir.0.join(SAVES_FILE);
    let older = Saves::default().with(set(false, 1, &["a"]));
    std::fs::write(dir.0.join("salvos.json.bak"), serde_json::to_vec(&older).unwrap()).unwrap();
    // uma pasta no lugar do arquivo: existe, mas a leitura falha
    std::fs::create_dir(&path).unwrap();

    let shelf = dir.shelf();
    assert!(shelf.change(|s| s.with(set(false, 3, &["c"]))).is_err());
    assert!(path.is_dir() && !dir.0.join("salvos.json.estragado").exists());

    // a leitura volta: o que está no disco vale, e não a cópia antiga nem uma lista vazia
    std::fs::remove_dir(&path).unwrap();
    let good = older.with(set(false, 2, &["b"]));
    std::fs::write(&path, serde_json::to_vec(&good).unwrap()).unwrap();
    shelf.change(|s| s.with(set(false, 3, &["c"]))).unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains(&good.list[0].id));
    assert_eq!(std::fs::read_to_string(&path).unwrap().matches("savedAt").count(), 3);
}

#[test]
fn a_second_broken_file_does_not_replace_the_first_one_kept_aside() {
    let dir = TempDir::new("duas-vezes");
    for (at, garbage) in [(1, "primeiro"), (2, "segundo")] {
        std::fs::write(dir.0.join(SAVES_FILE), garbage).unwrap();
        dir.shelf().change(|s| s.with(set(false, at, &["a"]))).unwrap();
    }
    let aside = |name: &str| std::fs::read_to_string(dir.0.join(name)).unwrap();
    assert_eq!((aside("salvos.json.estragado"), aside("salvos.json.2.estragado")), ("primeiro".into(), "segundo".into()));
}

// ---------------- reinício sem escrever na segunda abertura ----------------

#[test]
fn opening_the_app_again_writes_nothing_before_it_really_starts() {
    let dir = TempDir::new("segunda");
    annotate(&dir, vec![saved("a", 1)], false);
    Recovery::load(&dir.0, true);
    assert!(!dir.0.join(SAVES_FILE).exists(), "a segunda abertura para antes de começar");
    std::fs::write(dir.0.join(SAVES_FILE), b"lixo").unwrap();
    Recovery::load(&dir.0, true);
    assert_eq!(std::fs::read(dir.0.join(SAVES_FILE)).unwrap(), b"lixo");
}

#[test]
fn deleting_the_automatic_save_leaves_the_startup_question_as_it_was() {
    let dir = TempDir::new("pergunta");
    annotate(&dir, vec![saved("a", 1)], false);
    let before = std::fs::read(dir.0.join(FILE)).unwrap();
    let recovery = Recovery::load(&dir.0, true);
    recovery.keep_automatic();
    let id = recovery.saved_sets().unwrap()[0].id.clone();

    recovery.delete_saved(&id).unwrap();

    assert_eq!(std::fs::read(dir.0.join(FILE)).unwrap(), before);
    let again = Recovery::load(&dir.0, true);
    assert!(!again.keep_automatic() && again.saved_sets().unwrap().is_empty() && again.interrupted);
}

#[test]
fn an_automatic_save_that_could_not_be_written_is_tried_again() {
    let dir = TempDir::new("de-novo");
    annotate(&dir, vec![saved("a", 1)], false);
    std::fs::create_dir(dir.0.join(SAVES_FILE)).unwrap();
    let recovery = Recovery::load(&dir.0, true);
    assert!(!recovery.keep_automatic() && recovery.saved_sets().is_err());

    std::fs::remove_dir(dir.0.join(SAVES_FILE)).unwrap();

    assert!(recovery.keep_automatic());
    assert_eq!(recovery.saved_sets().unwrap().len(), 1);
}

#[test]
fn a_file_from_before_the_logon_mark_still_loads_and_the_mark_survives_changes() {
    let dir = TempDir::new("sem-marca");
    let old = r#"{"list":[{"id":"x","savedAt":1,"terminals":[{"provider":"claude","cwd":"/dev/app"}]}]}"#;
    std::fs::write(dir.0.join(SAVES_FILE), old).unwrap();
    let saves = dir.shelf().all().unwrap();
    assert_eq!((saves.list.len(), saves.auto_logon.as_str()), (1, ""));

    let marked = saves.after_restart("agora", set(true, 2, &["a"]));
    let changed = marked.without("x").renamed("y", None).following(&[]).with(set(false, 3, &["b"]));
    assert_eq!(changed.auto_logon, "agora");
    assert_eq!(changed.after_restart("agora", set(true, 4, &["c"])), changed);
}

#[test]
fn the_development_build_also_writes_before_closing_in_its_own_file() {
    let dir = TempDir::new("desenvolvimento");
    annotate(&dir, vec![saved("antes", 1)], false);
    let list = std::fs::read(dir.0.join(FILE)).unwrap();
    let recovery = Recovery::load(&dir.0, false);
    let mut on_disk = 0;
    let close = |_| {
        on_disk = Shelf::open(dir.0.join(DEV_SAVES_FILE)).all().unwrap().list.len();
        Ok(())
    };
    let sessions = described(vec![claude(1, TerminalState::Idle)]);

    recovery.close_and_note(sessions, None, false, still, close, Vec::new).unwrap();

    assert_eq!(on_disk, 1);
    assert!(!dir.0.join(SAVES_FILE).exists(), "o do app instalado não é tocado");
    assert_eq!(std::fs::read(dir.0.join(FILE)).unwrap(), list, "a lista dele também não");
}

#[test]
fn what_was_closed_leaves_the_list_of_open_terminals_right_away() {
    let dir = TempDir::new("anota");
    let recovery = Recovery::load(&dir.0, true);
    recovery.observe(vec![saved("conversa1", 1), saved("conversa2", 2)]);
    let open = || Store::load(&dir.0.join(FILE)).open;
    let busy = described(vec![claude(1, TerminalState::Working)]);
    recovery.close_and_note(busy, None, false, still, |_| panic!("não fecha"), || panic!("nada mudou")).unwrap();
    assert_eq!(open().len(), 2);

    let sessions = described(vec![claude(1, TerminalState::Idle)]);
    recovery.close_and_note(sessions, None, false, still, |_| Ok(()), || vec![saved("conversa2", 2)]).unwrap();

    assert_eq!(ids(&open()), ["conversa2"]);
}

#[test]
fn a_parked_conversation_is_followed_from_the_old_id_to_the_new() {
    let dir = TempDir::new("segue");
    let recovery = Recovery::load(&dir.0, true);
    recovery.shelf.change(|s| s.with(set(false, 1, &["velha"]))).unwrap();
    let parked = claude(1, TerminalState::Idle);
    let resume = Resume { session_id: Some("nova".into()), replaces: Some("velha".into()), ..parked.resume.clone() };
    let sessions = [TerminalSession { resume, ..parked }];

    assert!(recovery.follow(&sessions));

    assert_eq!(ids(&dir.shelf().all().unwrap().list[0].terminals), ["nova"]);
    assert!(!recovery.follow(&sessions), "sem nada a trocar, nada é gravado");
}

#[test]
fn reopening_the_lost_ones_during_another_operation_says_so() {
    let dir = TempDir::new("perdidos-ocupado");
    // sem perdidos: nem com a trava quebrada algum terminal seria aberto
    let recovery = Recovery::load(&dir.0, false);
    let _operation = recovery.begin().unwrap();

    let result = recovery.reopen_all();

    assert_eq!((result.opened, result.failures), (0, vec!["Espere a operação anterior terminar.".to_string()]));
}

#[test]
fn a_terminal_reported_gone_is_read_again_before_being_believed() {
    let run = |answers: &[Result<(), &str>]| {
        let (mut answers, mut reads) = (answers.iter(), 0);
        let end = || answers.next().expect("chamada a mais").map_err(String::from);
        let result = confirming_gone(end, || reads += 1);
        (result, reads)
    };
    assert_eq!(run(&[Ok(())]), (Ok(()), 0));
    assert_eq!(run(&[Err(GONE), Ok(())]), (Ok(()), 1));
    assert_eq!(run(&[Err(GONE), Err(GONE)]), (Err(GONE.to_string()), 1));
    assert_eq!(run(&[Err("outro erro")]), (Err("outro erro".to_string()), 0));
}

// ---------------- reabrir ----------------

#[test]
fn only_what_is_missing_is_opened_and_the_save_stays() {
    let dir = TempDir::new("reabrir");
    let shelf = dir.shelf();
    shelf.change(|s| s.with(set(false, 1, &["a", "b", "c"]))).unwrap();
    let before = shelf.all().unwrap();
    let set = before.list[0].clone();
    let mut opened = Vec::new();
    let mut open = |s: &Saved| {
        opened.push(s.session.clone().unwrap());
        if s.session.as_deref() == Some("c") { Err("sem pasta".to_string()) } else { Ok(()) }
    };

    let result = reopen_set(&set, None, &[saved("b", 9)], &mut open).unwrap();
    assert_eq!((result.opened, result.already_open, result.failures), (1, 1, vec!["sem pasta".to_string()]));
    let one = reopen_set(&set, Some(1), &[], &mut open).unwrap();
    assert_eq!((one.opened, one.already_open), (1, 0));
    assert!(reopen_set(&set, Some(3), &[], &mut open).is_err());

    assert_eq!(opened, ["a", "c", "b"]);
    assert_eq!((shelf.all().unwrap(), dir.shelf().all().unwrap()), (before.clone(), before));
}

#[test]
fn a_terminal_still_asking_something_counts_as_open() {
    let starting = |conversation| {
        let asking = terminal(1, Provider::Claude, conversation, TerminalState::Waiting);
        TerminalSession { starting: true, ..asking }
    };
    let open = open_now(vec![starting(Some("a")), starting(None)], &mut Rollouts::default());
    assert_eq!(ids(&open), ["a", "-"]);
}

#[test]
fn a_claude_in_which_nothing_was_asked_has_no_conversation_to_compare() {
    // reabre como terminal novo, com outro id: vale a pasta, para não abrir em dobro
    let none = |_: &Saved| false;
    let codex = Saved { provider: Provider::Codex, ..saved("c", 1) };
    assert_eq!(resumable(saved("sem-registro", 1), none).session, None);
    assert_eq!(resumable(codex, none).session.as_deref(), Some("c"));
    assert_eq!(resumable(saved("s", 1), |_| true).session.as_deref(), Some("s"));
}
