//! Quanto custa cada etapa da leitura dos terminais desta máquina. Só lê, e só escreve números:
//! `CCU_LIVE_BIN=<pasta dos comandos> cargo test measure_reading -- --ignored --nocapture`

use super::processes::{detail_kind, detailed_pids, nothing_changed, proc_info, LAUNCH_DATA};
use super::*;
use crate::console::tests::test_helper;
use std::time::Duration;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};

const ROUNDS: usize = 40;

/// Mediana e pior caso de `step`, em milissegundos.
fn time<T>(label: &str, mut step: impl FnMut() -> T) -> T {
    let mut last = step();
    let mut samples: Vec<Duration> = (0..ROUNDS)
        .map(|_| {
            let start = Instant::now();
            last = step();
            start.elapsed()
        })
        .collect();
    samples.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!("{label:<34} mediana {:>8.3} ms   pior {:>8.3} ms", ms(samples[ROUNDS / 2]), ms(samples[ROUNDS - 1]));
    last
}

fn measure_processes(system: &mut System) {
    let basics = ProcessRefreshKind::nothing().without_tasks();
    time("lista completa de processos", || system.refresh_processes_specifics(ProcessesToUpdate::All, true, basics));
    time("conferir só os pids", || nothing_changed(system));
    let detailed = time("separar claude/codex/host", || detailed_pids(system));
    for (label, launch_data) in [("detalhar relendo tudo", UpdateKind::Always), ("detalhar como é", LAUNCH_DATA)] {
        time(label, || {
            system.refresh_processes_specifics(ProcessesToUpdate::Some(&detailed), false, detail_kind(launch_data))
        });
    }
    let procs: HashMap<u32, ProcInfo> =
        time("montar ProcInfo", || system.processes().iter().map(|(pid, p)| (pid.as_u32(), proc_info(p))).collect());
    println!("processos: {}   detalhados: {}", procs.len(), detailed.len());
}

/// Em quantas leituras, uma por segundo, a lista completa é dispensada.
fn count_unchanged(system: &mut System) {
    let mut same = 0;
    for _ in 0..ROUNDS {
        std::thread::sleep(Duration::from_secs(1));
        same += u32::from(nothing_changed(system));
        system_processes(system);
    }
    println!("leituras de 1 s sem processo aberto nem fechado: {same} de {ROUNDS}");
}

#[test]
#[ignore = "lê os terminais abertos"]
fn measure_reading() {
    let mut system = System::new();
    system_processes(&mut system);
    measure_processes(&mut system);
    count_unchanged(&mut system);
    time("system_processes", || system_processes(&mut system));

    let dirs = session_dirs();
    time("só listar sessões (da pasta)", || {
        let entries = dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().filter_map(Result::ok);
        entries.filter_map(|e| e.metadata().ok().map(|m| (m.len(), m.modified().ok()))).count()
    });
    let files = time("read_claude_files", || read_claude_files(&dirs));
    let found = time("open_sessions (System reusado)", || open_sessions(&mut system));
    time("open_sessions (System novo)", || open_sessions(&mut System::new()));
    time("project_root de cada terminal", || found.iter().map(|s| project_root(&s.cwd)).collect::<Vec<_>>());
    let pids: Vec<u32> = found.iter().map(|s| s.pid).collect();
    let mut screens = ScreenReader::default();
    let round = time("telas", || screens.read(&pids, Instant::now(), test_helper));
    let hosts: Vec<u32> = found.iter().filter_map(|s| s.host).collect();
    time("hosted::statuses", || hosted::statuses(&hosts));
    let mut reading = Reading::default();
    time("with_answers", || reading.with_answers(found.clone()));
    let read = round.snapshots.iter().filter(|s| s.screen.is_some()).count();
    println!("terminais: {}   arquivos de sessão: {}   hosts: {}   telas lidas: {read}", found.len(), files.len(), hosts.len());
}
