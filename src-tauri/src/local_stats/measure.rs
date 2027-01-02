//! Medição sobre os registros reais desta máquina. Só lê, e só imprime números:
//! `cargo test --release medir_dados_reais -- --ignored --nocapture`

use super::*;
use crate::codex::CodexScanner;
use crate::state::Snapshot;

const REPEAT: usize = 7;

fn median_ms(mut f: impl FnMut()) -> f64 {
    let mut times: Vec<f64> = (0..REPEAT)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[REPEAT / 2]
}

fn read_bytes(s: &Scanner) -> u64 {
    s.files.values().map(|f| f.offset).sum()
}

fn print_peak_memory(label: &str) {
    let script = format!("$p = Get-Process -Id {}; \"$($p.PeakWorkingSet64) $($p.PeakPagedMemorySize64) $($p.PrivateMemorySize64)\"", std::process::id());
    let Ok(out) = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).output() else { return };
    let mb: Vec<u64> = String::from_utf8_lossy(&out.stdout).split_whitespace().filter_map(|v| v.parse::<u64>().ok()).map(|v| v / 1_048_576).collect();
    println!("{label}: [pico working set, pico privado, privado agora] MB = {mb:?}");
}

#[test]
#[ignore = "lê os registros reais; rode só para medir"]
fn medir_dados_reais() {
    let t = Instant::now();
    let mut s = Scanner::new();
    s.scan();
    println!("1ª varredura: {} ms (descoberta do Desktop {} ms)", t.elapsed().as_millis(), s.sources.discovery_ms);
    // arquivos maiores que o limite por varredura terminam nas seguintes
    let (mut passes, mut total) = (1, t.elapsed());
    loop {
        let before = read_bytes(&s);
        let t = Instant::now();
        s.scan();
        if read_bytes(&s) - before < 1_000_000 {
            break;
        }
        (passes, total) = (passes + 1, total + t.elapsed());
    }
    println!("varreduras até ler tudo: {passes}, {} ms, {} MB", total.as_millis(), read_bytes(&s) / 1_048_576);
    print_peak_memory("depois da primeira leitura (Claude)");

    println!("varredura sem novidade: {:.2} ms", median_ms(|| s.scan()));
    let mut local = s.compute(None);
    println!("compute: {:.2} ms", median_ms(|| local = s.compute(None)));
    println!("arquivos {} | registros {} (capacidade {}, {} bytes por entrada)", s.files.len(), s.records.len(), s.records.capacity(), std::mem::size_of::<(u64, Rec)>() + 1);
    println!("mapa de arquivos: capacidade {}; modelos {}; projetos {}; sessões {}", s.files.capacity(), s.models.names.len(), s.projects.names.len(), s.sessions.names.len());

    let mut codex = CodexScanner::default();
    let t = Instant::now();
    let mut codex_snapshot = codex.scan();
    println!("Codex 1ª varredura: {} ms", t.elapsed().as_millis());
    println!("Codex sem novidade: {:.2} ms", median_ms(|| codex_snapshot = codex.scan()));
    print_peak_memory("no fim");

    let snapshot = Snapshot { local: Some(local), codex: Some(Box::new(codex_snapshot)), ..Default::default() };
    println!("Snapshot em JSON: {} bytes", serde_json::to_string(&snapshot).map(|j| j.len()).unwrap_or(0));
    println!("serializar o Snapshot: {:.2} ms", median_ms(|| drop(serde_json::to_string(&snapshot))));
}
